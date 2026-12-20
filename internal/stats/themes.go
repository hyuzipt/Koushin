package stats

import (
	"math"
	"regexp"
	"sort"
	"strings"
)

// OP/ED classification: for each watched episode that has an opening or
// ending (per AnimeThemes' episode ranges, recorded in WatchSession.Themes),
// decide whether it was watched or skipped, from data Koushin recorded
// itself. No network, no audio analysis, no external skip-time services.
//
// Methods, most reliable first:
//
//   - chapters (high): the file has chapters titled Opening/OP/Ending/ED...;
//     most of the chapter played = watched, jumped over or stopped at = skipped.
//   - played (high): the opening part of the episode played without a gap,
//     so the OP was watched wherever it is; or playback reached the very end
//     without a gap in the last minutes, so the ED was watched.
//   - pattern (estimate): the user's own habits in the same show: a jump of
//     about an OP's length starting at a similar position in several
//     episodes, or stopping a similar time before the end in several
//     episodes. 3+ episodes = medium, 2 = low. One episode alone never counts.
//
// Everything else is unknown. Wrapped only uses high/medium results for skip
// statistics (ThemeResult.Reliable) and shows the coverage.

// Classification results.
const (
	ThemeWatched = "watched"
	ThemeSkipped = "skipped"
	ThemeUnknown = "unknown"

	MethodChapters = "chapters"
	MethodPlayed   = "played"
	MethodPattern  = "pattern"

	ConfHigh   = "high"
	ConfMedium = "medium"
	ConfLow    = "low"
)

// Classification thresholds (re-running ClassifyThemes on old journals with
// new values is fine: only raw measurements are stored).
const (
	opWindowSec     = 600.0 // the OP is assumed to be within the first 10 min (or half the episode)
	edWindowSec     = 240.0 // the ED is assumed to be within the last 4 min (or quarter)
	veryEndSec      = 20.0  // "reached the very end": at most this much left unplayed
	themeMinSec     = 60.0  // an OP/ED-sized jump or stop: between these lengths
	themeMaxSec     = 150.0 //
	edStopMaxSec    = 240.0 // stopping up to this long before the end can be an ED skip
	quickSeekGap    = 5.0   // seeks this close together (real seconds) form one jump
	quickSeekPlayed = 6.0   // ...with at most this much played between them
	patternPosTol   = 45.0  // same jump: start within this many seconds (cold opens vary)
	patternLenTol   = 30.0  // ...and length within this many seconds
	patternStopTol  = 20.0  // same ED stop: remaining time within this many seconds
	chapterPlayed   = 0.7   // share of a chapter played to count it as watched
	chapterSkipped  = 0.3   // share of a chapter played at most to count it as skipped
)

var (
	opChapterRe = regexp.MustCompile(`(?i)^(nc\s*)?(op|opening|intro)(\s*\d+)?(\W|$)|\bopening\b|オープニング`)
	edChapterRe = regexp.MustCompile(`(?i)^(nc\s*)?(ed|ending|outro|credits)(\s*\d+)?(\W|$)|\bending\b|\bend credits\b|エンディング`)
)

// ThemeResult is the classification of one theme in one watched episode.
type ThemeResult struct {
	Anime      string   `json:"anime"` // AnimeKey
	AniID      int      `json:"ani,omitempty"`
	Title      string   `json:"title,omitempty"`
	Episode    string   `json:"ep"`
	Theme      ThemeRef `json:"theme"`
	Status     string   `json:"status"`           // ThemeWatched, ThemeSkipped, ThemeUnknown
	Method     string   `json:"method,omitempty"` // MethodChapters, MethodPlayed, MethodPattern
	Confidence string   `json:"conf,omitempty"`   // ConfHigh, ConfMedium, ConfLow
}

// Reliable reports whether the result is good enough for skip statistics.
func (r ThemeResult) Reliable() bool {
	return r.Status != ThemeUnknown && (r.Confidence == ConfHigh || r.Confidence == ConfMedium)
}

// jump is one forward position jump (several quick seeks merged).
type jump struct{ from, to float64 }

func (j jump) length() float64 { return j.to - j.from }

type themeEpisode struct {
	anime, ep string
	aniID     int
	title     string
	viewed    bool // at least one session that wasn't a glimpse
	dur       float64
	played    []posRange
	jumps     []jump
	chapters  []Chapter
	themes    []ThemeRef // exact ones only, by ID
	order     int64      // first session start, for stable output
}

func (e *themeEpisode) maxEnd() float64 {
	if len(e.played) == 0 {
		return 0
	}
	return e.played[len(e.played)-1].b
}

// covered returns how many seconds of [a, b] played.
func (e *themeEpisode) covered(a, b float64) float64 {
	var sec float64
	for _, r := range e.played {
		lo, hi := math.Max(a, r.a), math.Min(b, r.b)
		if hi > lo {
			sec += hi - lo
		}
	}
	return sec
}

// ClassifyThemes classifies the openings and endings of every watched episode
// in sessions (e.g. one year of KindWatch events). Episodes are identified by
// anime and episode number; all sessions of an episode are combined.
func ClassifyThemes(sessions []*WatchSession) []ThemeResult {
	eps := map[string]*themeEpisode{}
	shows := map[string][]*themeEpisode{}
	for _, w := range sessions {
		if w == nil {
			continue
		}
		key := AnimeKey(w.AniID, firstNonEmpty(w.Title, w.ParsedTitle))
		if key == "" {
			continue
		}
		ek := key + ":" + w.Episode
		e := eps[ek]
		if e == nil {
			e = &themeEpisode{anime: key, ep: w.Episode, aniID: w.AniID, order: w.Start}
			eps[ek] = e
			shows[key] = append(shows[key], e)
		}
		e.title = firstNonEmpty(w.Title, w.ParsedTitle, e.title)
		e.viewed = e.viewed || w.PlaySec >= GlimpseSec
		e.dur = math.Max(e.dur, w.Duration)
		if w.Start < e.order {
			e.order = w.Start
		}
		for _, r := range w.Played {
			e.played = append(e.played, posRange{r[0], r[1]})
		}
		e.jumps = append(e.jumps, sessionJumps(w.Seeks)...)
		if len(e.chapters) == 0 && len(w.Chapters) > 0 {
			e.chapters = w.Chapters
		}
		for _, t := range w.Themes {
			if t.Exact && !hasTheme(e.themes, t.ID) {
				e.themes = append(e.themes, t)
			}
		}
	}

	var out []ThemeResult
	list := make([]*themeEpisode, 0, len(eps))
	for _, e := range eps {
		e.played = mergeRanges(e.played)
		list = append(list, e)
	}
	sort.Slice(list, func(i, j int) bool {
		if list[i].order != list[j].order {
			return list[i].order < list[j].order
		}
		return list[i].anime+":"+list[i].ep < list[j].anime+":"+list[j].ep
	})
	for _, e := range list {
		if !e.viewed || len(e.themes) == 0 {
			continue
		}
		var op, ed *ThemeResult
		for _, t := range e.themes {
			var r ThemeResult
			switch t.Type {
			case "OP":
				if op == nil {
					c := classifyOP(e, shows[e.anime])
					op = &c
				}
				r = *op
			case "ED":
				if ed == nil {
					c := classifyED(e, shows[e.anime])
					ed = &c
				}
				r = *ed
			default:
				continue
			}
			r.Anime, r.AniID, r.Title, r.Episode, r.Theme = e.anime, e.aniID, e.title, e.ep, t
			out = append(out, r)
		}
	}
	return out
}

func hasTheme(list []ThemeRef, id int) bool {
	for _, t := range list {
		if t.ID == id {
			return true
		}
	}
	return false
}

// sessionJumps merges a session's seeks into forward jumps: several quick
// seeks in a row (arrow keys held or tapped) are one jump.
func sessionJumps(seeks [][3]float64) []jump {
	var out []jump
	var cur jump
	var lastAt float64
	open := false
	flush := func() {
		if open && cur.length() > 1 {
			out = append(out, cur)
		}
		open = false
	}
	for _, s := range seeks {
		from, to, at := s[0], s[1], s[2]
		if open && at-lastAt <= quickSeekGap && from-cur.to >= -2 && from-cur.to <= quickSeekPlayed {
			cur.to = to
		} else {
			flush()
			cur, open = jump{from, to}, true
		}
		lastAt = at
	}
	flush()
	return out
}

func mergeRanges(rs []posRange) []posRange {
	if len(rs) < 2 {
		return rs
	}
	sort.Slice(rs, func(i, j int) bool { return rs[i].a < rs[j].a })
	out := rs[:1]
	for _, r := range rs[1:] {
		last := &out[len(out)-1]
		if r.a <= last.b+1 {
			last.b = math.Max(last.b, r.b)
			continue
		}
		out = append(out, r)
	}
	return out
}

// chapterSpan finds the chapter matching re ([start, end) in seconds). For
// the ED the last match is used (an "Ending" in the middle is unusual).
func chapterSpan(e *themeEpisode, re *regexp.Regexp, last bool) (a, b float64, ok bool) {
	idx := -1
	for i, c := range e.chapters {
		if re.MatchString(strings.TrimSpace(c.Title)) {
			if re == edChapterRe && opChapterRe.MatchString(c.Title) {
				continue // "Opening Credits"
			}
			idx = i
			if !last {
				break
			}
		}
	}
	if idx < 0 {
		return 0, 0, false
	}
	a = e.chapters[idx].T
	b = e.dur
	if idx+1 < len(e.chapters) {
		b = e.chapters[idx+1].T
	}
	// Ignore implausible chapters (a whole "part" titled Opening...).
	if b-a < 20 || b-a > 300 {
		return 0, 0, false
	}
	return a, b, true
}

func result(status, method, conf string) ThemeResult {
	return ThemeResult{Status: status, Method: method, Confidence: conf}
}

func classifyOP(e *themeEpisode, show []*themeEpisode) ThemeResult {
	// Chapters (exact).
	if a, b, ok := chapterSpan(e, opChapterRe, false); ok {
		n := b - a
		played := e.covered(a, b)
		switch {
		case played >= chapterPlayed*n:
			return result(ThemeWatched, MethodChapters, ConfHigh)
		case played <= chapterSkipped*n && jumpedOver(e.jumps, a, b):
			return result(ThemeSkipped, MethodChapters, ConfHigh)
		}
	}
	// The opening part of the episode played without a gap.
	w := opWindowSec
	if e.dur > 0 {
		w = math.Min(w, 0.5*e.dur)
	}
	if e.covered(0, w) >= w-math.Max(3, 0.02*w) {
		return result(ThemeWatched, MethodPlayed, ConfHigh)
	}
	// The user's own pattern in this show.
	best := 0
	for _, j := range e.jumps {
		if !isOPJump(e, j) {
			continue
		}
		support := 1
		for _, o := range show {
			if o == e {
				continue
			}
			for _, oj := range o.jumps {
				if isOPJump(o, oj) && math.Abs(oj.from-j.from) <= patternPosTol && math.Abs(oj.length()-j.length()) <= patternLenTol {
					support++
					break
				}
			}
		}
		best = max(best, support)
	}
	return patternResult(best)
}

func isOPJump(e *themeEpisode, j jump) bool {
	limit := opWindowSec + themeMaxSec
	if e.dur > 0 {
		limit = math.Min(limit, 0.5*e.dur)
	}
	return j.from < limit && j.length() >= themeMinSec && j.length() <= themeMaxSec
}

// jumpedOver reports whether a jump skipped most of [a, b].
func jumpedOver(jumps []jump, a, b float64) bool {
	for _, j := range jumps {
		lo, hi := math.Max(a, j.from), math.Min(b, j.to)
		if hi-lo >= 0.6*(b-a) {
			return true
		}
	}
	return false
}

func classifyED(e *themeEpisode, show []*themeEpisode) ThemeResult {
	end := e.maxEnd()
	// Chapters (exact).
	if a, b, ok := chapterSpan(e, edChapterRe, true); ok {
		n := b - a
		played := e.covered(a, b)
		switch {
		case played >= chapterPlayed*n:
			return result(ThemeWatched, MethodChapters, ConfHigh)
		case played <= chapterSkipped*n && (jumpedOver(e.jumps, a, b) || (end >= a-15 && end <= a+chapterSkipped*n)):
			// Jumped past it, or stopped right at it.
			return result(ThemeSkipped, MethodChapters, ConfHigh)
		}
	}
	if e.dur <= 0 {
		return result(ThemeUnknown, "", "")
	}
	// Reached the very end with no gap in the last minutes.
	w := math.Min(edWindowSec, 0.25*e.dur)
	if end >= e.dur-veryEndSec && e.covered(e.dur-w, end) >= (end-(e.dur-w))-math.Max(3, 0.02*w) {
		return result(ThemeWatched, MethodPlayed, ConfHigh)
	}
	// The user's own pattern in this show: stopping a similar time before
	// the end, or jumping over a similar stretch near the end.
	best := 0
	if rem, ok := edStop(e); ok {
		support := 1
		for _, o := range show {
			if o == e {
				continue
			}
			if orem, ok := edStop(o); ok && math.Abs(orem-rem) <= patternStopTol {
				support++
			}
		}
		best = support
	}
	for _, j := range e.jumps {
		if !isEDJump(e, j) {
			continue
		}
		support := 1
		for _, o := range show {
			if o == e {
				continue
			}
			for _, oj := range o.jumps {
				if isEDJump(o, oj) && math.Abs((o.dur-oj.from)-(e.dur-j.from)) <= patternPosTol && math.Abs(oj.length()-j.length()) <= patternLenTol {
					support++
					break
				}
			}
		}
		best = max(best, support)
	}
	return patternResult(best)
}

// edStop returns how long before the end the episode stopped, if that looks
// like stopping at the ED: completed, and an ED-sized stretch (not just a
// next-episode preview) left.
func edStop(e *themeEpisode) (float64, bool) {
	if e.dur <= 0 {
		return 0, false
	}
	end := e.maxEnd()
	rem := e.dur - end
	if end < CompleteRatio*e.dur || rem < themeMinSec || rem > edStopMaxSec {
		return 0, false
	}
	return rem, true
}

func isEDJump(e *themeEpisode, j jump) bool {
	if e.dur <= 0 {
		return false
	}
	w := math.Max(edWindowSec+themeMaxSec, 0.25*e.dur)
	return j.from >= e.dur-w && j.length() >= themeMinSec && j.length() <= themeMaxSec
}

func patternResult(support int) ThemeResult {
	switch {
	case support >= 3:
		return result(ThemeSkipped, MethodPattern, ConfMedium)
	case support == 2:
		return result(ThemeSkipped, MethodPattern, ConfLow)
	}
	return result(ThemeUnknown, "", "")
}

// ThemeCount is how often a theme came up in the classified episodes.
type ThemeCount struct {
	Theme    ThemeRef `json:"theme"`
	AniID    int      `json:"ani,omitempty"`
	Title    string   `json:"title,omitempty"`
	Episodes int      `json:"episodes"` // watched episodes it belongs to (always available)
	Watched  int      `json:"watched"`  // ...classified as watched (high/medium)
	Skipped  int      `json:"skipped"`  // ...classified as skipped (high/medium)
}

// CountThemes totals results per theme, most episodes first.
func CountThemes(results []ThemeResult) []ThemeCount {
	byID := map[int]*ThemeCount{}
	var order []int
	for _, r := range results {
		c := byID[r.Theme.ID]
		if c == nil {
			c = &ThemeCount{Theme: r.Theme, AniID: r.AniID, Title: r.Title}
			byID[r.Theme.ID] = c
			order = append(order, r.Theme.ID)
		}
		c.Episodes++
		if r.Reliable() {
			switch r.Status {
			case ThemeWatched:
				c.Watched++
			case ThemeSkipped:
				c.Skipped++
			}
		}
	}
	out := make([]ThemeCount, 0, len(order))
	for _, id := range order {
		out = append(out, *byID[id])
	}
	sort.SliceStable(out, func(i, j int) bool { return out[i].Episodes > out[j].Episodes })
	return out
}

// ThemeCoverage returns how many results are reliable out of all, for "based
// on 84% of your episodes".
func ThemeCoverage(results []ThemeResult) (reliable, total int) {
	for _, r := range results {
		if r.Reliable() {
			reliable++
		}
	}
	return reliable, len(results)
}
