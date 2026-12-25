package main

// wrapped_build.go turns the fetched AniList data and Koushin's own
// statistics into the Wrapped data model. It's pure (no network, no clock):
// everything comes in through wrappedInputs, so it's tested with fixtures.
//
// What "belongs to the year" (docs/wrapped/DESIGN.md §4):
//   - AniList dates (startedAt/completedAt) are compared as calendar dates;
//     AniList timestamps are read in the local zone.
//   - Episodes in the year are rebuilt from list activities with a progress
//     pointer ("12 - 14" counts 3). updatedAt is never a watch date.
//   - Scores, statuses and popularity are taken as they are now.

import (
	"fmt"
	"math"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"time"

	"koushin/internal/stats"
)

type wrappedInputs struct {
	Year    int
	Dates   wrappedDates
	Now     time.Time // generation time; its zone is the local zone
	Koushin *stats.KoushinYear
	AniList *alData          // nil when not signed in
	Public  map[int]*alMedia // titles/covers for Koushin's shows (any sign-in state)
	Opening *wrappedOpening  // the opening for "guess the opening", nil without one
}

// imageRef is an image the page needs, downloaded at freeze time.
type imageRef struct {
	Key, URL string
}

// yearEntry is one list entry that belongs to the year.
type yearEntry struct {
	e         *alEntry
	key       string // media key
	eps       int    // episodes (or chapters) logged in the year
	rewatched bool
	atLeast   bool // carried-over progress couldn't be counted
	minutes   float64
	started   bool // started in the year
	completed bool // completed in the year
	compEst   bool // completion date only from updatedAt (estimate)
	dropped   bool
	dropEst   bool
}

type wrappedBuilder struct {
	in         wrappedInputs
	loc        *time.Location
	win        stats.YearWindow
	doc        *wrappedDoc
	images     map[string]string // key -> URL
	adult      bool              // the user wants adult content shown
	acts       []*alActivity     // the year's activity, see activities
	rewatchEnd map[int]bool      // activity IDs of "completed" that end a rewatch
}

// activities returns the AniList activity that counts as this year's
// watching and reading, oldest first. Activity wins over list dates, except
// for titles whose finish date is before the year: logging an old show now
// (a new account, catching up on the list) isn't watching it now. Rewatches
// and rereads of those still count, including the "completed" that ends one
// (AniList logs a rewatch's last episode as "completed").
func (b *wrappedBuilder) activities() []*alActivity {
	if b.acts != nil || b.in.AniList == nil {
		return b.acts
	}
	old := map[int]bool{}
	for _, list := range [][]alEntry{b.in.AniList.Anime, b.in.AniList.Manga} {
		for _, e := range list {
			if y := e.CompletedAt.Year; y != nil && *y > 0 && *y < b.in.Year {
				old[e.Media.ID] = true
			}
		}
	}
	all := make([]*alActivity, 0, len(b.in.AniList.Activities))
	for i := range b.in.AniList.Activities {
		all = append(all, &b.in.AniList.Activities[i])
	}
	sort.SliceStable(all, func(i, j int) bool {
		if all[i].CreatedAt != all[j].CreatedAt {
			return all[i].CreatedAt < all[j].CreatedAt
		}
		return all[i].ID < all[j].ID
	})
	b.rewatchEnd = map[int]bool{}
	inRewatch := map[int]bool{}
	b.acts = make([]*alActivity, 0, len(all))
	for _, a := range all {
		id := a.Media.ID
		switch k, _, _ := classifyActivity(a); {
		case k == "rewatch":
			inRewatch[id] = true
		case k == "completed" && inRewatch[id]:
			inRewatch[id] = false
			b.rewatchEnd[a.ID] = true
		default:
			if k == "progress" {
				inRewatch[id] = false
			}
			if old[id] {
				continue
			}
		}
		b.acts = append(b.acts, a)
	}
	return b.acts
}

// buildWrapped computes the data model and the list of images it uses.
func buildWrapped(in wrappedInputs) (*wrappedDoc, []imageRef) {
	b := &wrappedBuilder{
		in:     in,
		loc:    in.Now.Location(),
		win:    in.Dates.window(in.Year),
		images: map[string]string{},
	}
	doc := &wrappedDoc{Schema: wrappedSchema, Year: in.Year, GeneratedAt: in.Now.Format(time.RFC3339), Media: map[string]*wMedia{}}
	doc.Window.From = fmt.Sprintf("%d-01-01", in.Year)
	doc.Window.Cutoff = in.Dates.Cutoff.String()
	b.doc = doc

	var anime, manga []*yearEntry
	if al := in.AniList; al != nil {
		doc.Sources.AniList.SignedIn = true
		b.adult = al.Viewer.Options.DisplayAdultContent
		doc.Sources.AniList.ActivityDisabled = activityDisabled(al.Viewer)
		doc.User = &wUser{Name: al.Viewer.Name}
		doc.ScoreFormat = al.Viewer.MediaListOptions.ScoreFormat
		if al.Viewer.Avatar.Large != "" {
			doc.User.Avatar = b.image("u", al.Viewer.Avatar.Large)
		}
		byMedia := b.activitiesByMedia()
		anime = b.yearEntries(al.Anime, "a", byMedia)
		manga = b.yearEntries(al.Manga, "m", byMedia)
		b.numbers(anime, manga)
		b.rank()
		b.watchOrder(anime, byMedia)
		b.top(anime)
		b.rated(anime)
		b.months()
		b.genres(anime)
		b.favGenre(anime)
		b.people(anime)
		b.seasons(anime)
		b.taste(anime)
		b.finished(anime)
		b.manga(manga)
		b.more(anime, byMedia)
	}
	b.calendar()
	b.koushin()
	b.guessOpening(anime)
	b.personality(anime, manga)
	b.games()

	refs := make([]imageRef, 0, len(b.images))
	for k, u := range b.images {
		refs = append(refs, imageRef{k, u})
	}
	sort.Slice(refs, func(i, j int) bool { return refs[i].Key < refs[j].Key })
	return doc, refs
}

// image registers an image to download and returns its key.
func (b *wrappedBuilder) image(key, url string) string {
	if url == "" || !allowedImageHost(url) {
		return ""
	}
	b.images[key] = url
	return key
}

// media adds a show/manga to the media map and returns its key.
func (b *wrappedBuilder) media(prefix string, m *alMedia, private bool) string {
	key := fmt.Sprintf("%s%d", prefix, m.ID)
	if have := b.doc.Media[key]; have != nil {
		have.Private = have.Private || private
		return key
	}
	b.doc.Media[key] = &wMedia{
		Title: m.title(), Cover: b.image(key, m.CoverImage.Large), Color: m.CoverImage.Color,
		Format: m.Format, Episodes: max(m.Episodes, m.Chapters), Season: m.Season, SeasonYear: m.SeasonYear,
		Adult: m.IsAdult, Private: private,
	}
	return key
}

// showable reports whether an entry may appear by name on a page.
func (b *wrappedBuilder) showable(y *yearEntry) bool { return b.adult || !y.e.Media.IsAdult }

func activityDisabled(v alViewer) bool {
	for _, d := range v.Options.DisabledListActivity {
		if d.Disabled && (d.Type == "CURRENT" || d.Type == "COMPLETED") {
			return true
		}
	}
	return false
}

// ---------------------------------------------------------------------------
// Dates and activities
// ---------------------------------------------------------------------------

// inWindowUnix reports whether a unix time (seconds) is in the window, read
// in the local zone.
func (b *wrappedBuilder) inWindowUnix(sec int64) bool {
	return sec > 0 && b.win.Contains(time.Unix(sec, 0).In(b.loc))
}

// inWindowFuzzy reports whether an AniList date is in the window. Partial
// dates in the year count (fuzzy).
func (b *wrappedBuilder) inWindowFuzzy(f alFuzzy) bool {
	if f.Year == nil || *f.Year != b.in.Year {
		return false
	}
	if f.Month == nil {
		return true
	}
	m := time.Month(*f.Month)
	c := b.in.Dates.Cutoff
	if c.Y > b.in.Year || m < c.M {
		return true
	}
	if m > c.M {
		return false
	}
	if f.Day == nil {
		return true // month of the cutoff without a day: include
	}
	return *f.Day < c.D
}

type alAct struct {
	at       time.Time
	a        *alActivity
	kind     string // progress, rewatch, completed, dropped, other
	from, to int
}

var progressRe = regexp.MustCompile(`^\s*(\d+)(?:\s*-\s*(\d+))?\s*$`)

// classifyActivity reads an activity's status string. Only "watched
// episode", "completed" and "plans to watch" are verified; the rest are
// matched leniently.
func classifyActivity(a *alActivity) (kind string, from, to int) {
	s := strings.ToLower(a.Status)
	if a.Progress != nil {
		if m := progressRe.FindStringSubmatch(*a.Progress); m != nil {
			from, _ = strconv.Atoi(m[1])
			to = from
			if m[2] != "" {
				to, _ = strconv.Atoi(m[2])
			}
			if to < from {
				from, to = to, from
			}
		}
	}
	switch {
	case strings.Contains(s, "rewatched") || strings.Contains(s, "reread"):
		kind = "rewatch"
	case strings.Contains(s, "watched") || strings.Contains(s, "read chapter"):
		kind = "progress"
	case strings.Contains(s, "completed"):
		kind = "completed"
	case strings.Contains(s, "dropped"):
		kind = "dropped"
	default:
		kind = "other"
	}
	if (kind == "progress" || kind == "rewatch") && to == 0 {
		kind = "other"
	}
	return
}

// activitiesByMedia groups the year's activities per media, oldest first.
func (b *wrappedBuilder) activitiesByMedia() map[int][]alAct {
	res := map[int][]alAct{}
	for _, a := range b.activities() {
		if !b.inWindowUnix(a.CreatedAt) {
			continue
		}
		k, f, t := classifyActivity(a)
		res[a.Media.ID] = append(res[a.Media.ID], alAct{at: time.Unix(a.CreatedAt, 0).In(b.loc), a: a, kind: k, from: f, to: t})
	}
	for _, list := range res {
		sort.SliceStable(list, func(i, j int) bool {
			if !list[i].at.Equal(list[j].at) {
				return list[i].at.Before(list[j].at)
			}
			return list[i].a.ID < list[j].a.ID
		})
	}
	return res
}

// minutesPerEpisode returns a show's episode length, or a default by format.
func minutesPerEpisode(m *alMedia) float64 {
	if m.Duration > 0 {
		return float64(m.Duration)
	}
	switch m.Format {
	case "TV_SHORT":
		return 5
	case "MOVIE":
		return 100
	case "MUSIC":
		return 4
	}
	return 24
}

// koushinWatched reports whether Koushin saw a show in the window.
func (b *wrappedBuilder) koushinWatched(aniID int) bool {
	if b.in.Koushin == nil {
		return false
	}
	for _, a := range b.in.Koushin.Anime {
		if a.AniID == aniID {
			return true
		}
	}
	return false
}

// importCutoffs finds bulk imports: 30+ entries created within 10 minutes.
func importedAt(list []alEntry) map[int]bool {
	times := make([]int64, 0, len(list))
	for _, e := range list {
		if e.CreatedAt > 0 {
			times = append(times, e.CreatedAt)
		}
	}
	sort.Slice(times, func(i, j int) bool { return times[i] < times[j] })
	bulk := map[int64]bool{}
	for i, j := 0, 0; i < len(times); i++ {
		for times[i]-times[j] > 600 {
			j++
		}
		if i-j+1 >= 30 {
			for k := j; k <= i; k++ {
				bulk[times[k]] = true
			}
		}
	}
	res := map[int]bool{}
	for _, e := range list {
		if bulk[e.CreatedAt] {
			res[e.ID] = true
		}
	}
	return res
}

// yearEntries picks the entries that belong to the year and counts what was
// watched (read) in it.
func (b *wrappedBuilder) yearEntries(list []alEntry, prefix string, byMedia map[int][]alAct) []*yearEntry {
	imports := importedAt(list)
	var res []*yearEntry
	for i := range list {
		e := &list[i]
		acts := byMedia[e.Media.ID]
		y := &yearEntry{e: e}
		y.started = b.inWindowFuzzy(e.StartedAt) ||
			(e.StartedAt.Year == nil && e.Status != aniStatusPlanning && !imports[e.ID] && b.inWindowUnix(e.CreatedAt))
		total := e.Media.Episodes
		if prefix == "m" {
			total = e.Media.Chapters
		}
		p, rp := -1, 0
		if y.started {
			p = 0
		}
		active := false
		for _, a := range acts {
			switch a.kind {
			case "progress":
				active = true
				if p >= 0 {
					y.eps += max(0, a.to-max(p, a.from-1))
				} else {
					y.eps += a.to - a.from + 1
				}
				p = max(p, a.to)
			case "rewatch":
				active = true
				y.rewatched = true
				if a.to <= rp {
					rp = 0 // started over: another rewatch
				}
				y.eps += max(0, a.to-max(rp, a.from-1))
				rp = a.to
			case "completed":
				active = true
				if b.rewatchEnd[a.a.ID] {
					// The last episode of a rewatch.
					if total > 0 {
						y.eps += max(0, total-rp)
					}
					rp = 0
					continue
				}
				y.completed = true
				switch {
				case p >= 0 && total > 0:
					y.eps += max(0, total-p)
					p = total
				case p < 0:
					y.atLeast = true
				}
			case "dropped":
				y.dropped = true
			}
		}
		if b.inWindowFuzzy(e.CompletedAt) {
			y.completed = true
		}
		if !y.dropped && e.Status == aniStatusDropped && b.inWindowUnix(e.UpdatedAt) {
			y.dropped, y.dropEst = true, true
		}
		if len(acts) == 0 && y.started {
			// No activities (activity off, or never logged): fall back on progress.
			if y.completed || e.Status == aniStatusCurrent || e.Status == aniStatusDropped || e.Status == aniStatusPaused {
				y.eps = e.Progress
			}
		}
		watched := active || y.completed || y.started || (prefix == "a" && b.koushinWatched(e.Media.ID))
		if !watched || e.Status == aniStatusPlanning && !active {
			continue
		}
		y.key = b.mediaKey(prefix, e)
		if prefix == "a" {
			y.minutes = float64(y.eps) * minutesPerEpisode(&e.Media)
			if e.Media.Format == "MOVIE" && e.Media.Duration > 0 {
				y.minutes = float64(min(y.eps, 1)) * float64(e.Media.Duration)
			}
		}
		res = append(res, y)
	}
	return res
}

// mediaKey returns the key a list entry will have, without registering it.
func (b *wrappedBuilder) mediaKey(prefix string, e *alEntry) string {
	return fmt.Sprintf("%s%d", prefix, e.Media.ID)
}

// use registers an entry's media (title, cover) for a page.
func (b *wrappedBuilder) use(y *yearEntry, prefix string) string {
	return b.media(prefix, &y.e.Media, y.e.Private)
}

// ---------------------------------------------------------------------------
// Sections
// ---------------------------------------------------------------------------

func (b *wrappedBuilder) numbers(anime, manga []*yearEntry) {
	n := &wNumbers{}
	eps, mins, atLeast := 0, 0.0, false
	for _, y := range anime {
		eps += y.eps
		mins += y.minutes
		atLeast = atLeast || y.atLeast
	}
	if len(anime) > 0 {
		n.Anime = &wNum{Value: float64(len(anime)), Source: srcAniList}
		n.Episodes = &wNum{Value: float64(eps), Source: srcAniList, AtLeast: atLeast}
		n.Hours = &wNum{Value: math.Round(mins / 60), Source: srcAniList, Estimate: true, AtLeast: atLeast}
	}
	chs, mAtLeast := 0, false
	for _, y := range manga {
		chs += y.eps
		mAtLeast = mAtLeast || y.atLeast
	}
	if len(manga) > 0 {
		n.Manga = &wNum{Value: float64(len(manga)), Source: srcAniList}
		n.Chapters = &wNum{Value: float64(chs), Source: srcAniList, AtLeast: mAtLeast}
	}
	if len(anime) >= 1 || len(manga) >= 1 {
		b.doc.Numbers = n
	}
}

// ranked returns the shown entries with episodes, most watched first.
func (b *wrappedBuilder) ranked(anime []*yearEntry) []*yearEntry {
	var list []*yearEntry
	for _, y := range anime {
		if y.eps > 0 && b.showable(y) {
			list = append(list, y)
		}
	}
	sort.SliceStable(list, func(i, j int) bool {
		a, c := list[i], list[j]
		if a.minutes != c.minutes {
			return a.minutes > c.minutes
		}
		if a.eps != c.eps {
			return a.eps > c.eps
		}
		if a.e.Score != c.e.Score {
			return a.e.Score > c.e.Score
		}
		return a.e.Media.ID < c.e.Media.ID
	})
	return list
}

func (b *wrappedBuilder) topItem(y *yearEntry) wTopItem {
	return wTopItem{Media: b.use(y, "a"), Episodes: y.eps, Hours: math.Round(y.minutes/6) / 10, Score: int(y.e.Score), Rewatch: y.rewatched}
}

func (b *wrappedBuilder) top(anime []*yearEntry) {
	list := b.ranked(anime)
	if len(list) < 3 {
		return
	}
	t := &wTop{Source: srcAniList, Estimate: true}
	for _, y := range list[:min(5, len(list))] {
		t.Items = append(t.Items, b.topItem(y))
	}
	b.doc.Top = t
	// Guess your #1: needs 6 shows, and #1 clearly ahead (≥ 10%).
	if len(list) >= 6 && list[0].minutes >= 1.1*list[1].minutes {
		opts := []string{t.Items[0].Media, b.use(list[3], "a"), b.use(list[min(5, len(list)-1)], "a")}
		// Deterministic shuffle so fixtures and replays are stable.
		r := (b.in.Year + list[0].e.Media.ID) % 3
		opts[0], opts[r] = opts[r], opts[0]
		b.doc.Games.GuessTop = &wGuessTop{Options: opts, Answer: t.Items[0].Media}
	}
}

// watchOrder picks 3-4 of your most watched shows that you started at least
// three weeks apart, for "put these in the order you started them". Only
// first watches that began this year qualify: the first activity must be
// episode 1, and rewatches or shows started in an earlier year are left out.
func (b *wrappedBuilder) watchOrder(anime []*yearEntry, byMedia map[int][]alAct) {
	type pick struct {
		y  *yearEntry
		at time.Time
	}
	var picks []pick
	for _, y := range b.ranked(anime) {
		if len(picks) == 4 {
			break
		}
		var first time.Time
		if sd := y.e.StartedAt; sd.Year != nil && *sd.Year > 0 {
			// The start date on the list wins over activity.
			if *sd.Year != b.in.Year || sd.Month == nil || !b.inWindowFuzzy(sd) {
				continue
			}
			d := 1
			if sd.Day != nil && *sd.Day > 0 {
				d = *sd.Day
			}
			first = time.Date(*sd.Year, time.Month(*sd.Month), d, 12, 0, 0, 0, b.loc)
		} else {
			for _, a := range byMedia[y.e.Media.ID] {
				if a.kind == "progress" || a.kind == "rewatch" {
					if a.kind == "progress" && a.from == 1 {
						first = a.at
					}
					break
				}
			}
		}
		if first.IsZero() {
			continue
		}
		ok := true
		for _, p := range picks {
			if d := first.Sub(p.at); d < 21*24*time.Hour && d > -21*24*time.Hour {
				ok = false
				break
			}
		}
		if ok {
			picks = append(picks, pick{y, first})
		}
	}
	if len(picks) < 3 {
		return
	}
	sort.Slice(picks, func(i, j int) bool { return picks[i].at.Before(picks[j].at) })
	for _, p := range picks {
		b.doc.Games.WatchOrder = append(b.doc.Games.WatchOrder, wOrderItem{Media: b.use(p.y, "a"), Date: p.at.Format("2006-01-02")})
	}
}

// shownScore writes an entry's score the way the user gave it on AniList.
// AniList converts the score to every format; a missing one (old data) is
// worked out from the 0-100 score.
func (b *wrappedBuilder) shownScore(e *alEntry) string {
	pick := func(v, max, fallback float64) float64 {
		if v <= 0 || v > max {
			v = fallback
		}
		return math.Min(max, math.Max(0, v))
	}
	switch b.doc.ScoreFormat {
	case "POINT_10_DECIMAL":
		v := pick(e.Score10D, 10, e.Score/10)
		return strconv.FormatFloat(math.Round(v*10)/10, 'f', -1, 64)
	case "POINT_10":
		return strconv.Itoa(int(pick(e.Score10, 10, math.Round(e.Score/10))))
	case "POINT_5":
		return strconv.Itoa(int(pick(e.Score5, 5, math.Round((e.Score+10)/20)))) + "★"
	case "POINT_3":
		f := 1.0
		if e.Score > 70 {
			f = 3
		} else if e.Score > 45 {
			f = 2
		}
		return [...]string{"🙁", "😐", "🙂"}[int(pick(e.Score3, 3, f))-1]
	}
	return strconv.Itoa(int(math.Round(e.Score)))
}

// ratedList is the user's top titles by score (at least min scored).
// Equal scores: finished this year first, then more time spent (episodes or
// chapters), then the AniList average, then the ID, so it's stable.
func (b *wrappedBuilder) ratedList(list []*yearEntry, prefix string, minScored int) *wRated {
	var scored []*yearEntry
	for _, y := range list {
		if y.e.Score > 0 && (y.eps > 0 || y.completed) {
			scored = append(scored, y)
		}
	}
	if len(scored) < minScored {
		return nil
	}
	r := &wRated{Source: srcAniList, Scored: len(scored)}
	var shown []*yearEntry
	for _, y := range scored {
		if b.showable(y) {
			shown = append(shown, y)
		}
	}
	sort.SliceStable(shown, func(i, j int) bool {
		a, c := shown[i], shown[j]
		switch {
		case a.e.Score != c.e.Score:
			return a.e.Score > c.e.Score
		case a.completed != c.completed:
			return a.completed
		case a.minutes != c.minutes:
			return a.minutes > c.minutes
		case a.eps != c.eps:
			return a.eps > c.eps
		case a.e.Media.MeanScore != c.e.Media.MeanScore:
			return a.e.Media.MeanScore > c.e.Media.MeanScore
		}
		return a.e.Media.ID < c.e.Media.ID
	})
	if len(shown) == 0 {
		return nil
	}
	for i, y := range shown[:min(5, len(shown))] {
		it := wRatedItem{Media: b.use(y, prefix), Score: int(y.e.Score), Shown: b.shownScore(y.e), Average: y.e.Media.MeanScore, Episodes: y.eps}
		if prefix == "a" {
			it.Hours = math.Round(y.minutes/6) / 10
		}
		it.Tied = i > 0 && shown[i-1].e.Score == y.e.Score
		r.Items = append(r.Items, it)
	}
	if len(shown) > 5 {
		last := shown[4].e.Score
		for _, y := range shown[5:] {
			if y.e.Score == last {
				r.MoreAtLast++
			}
		}
	}
	return r
}

// rated is the anime top 5 by score, and the "which did you score highest?"
// game: the #1 against two shows you watched a lot but scored clearly lower.
func (b *wrappedBuilder) rated(anime []*yearEntry) {
	r := b.ratedList(anime, "a", 3)
	if r == nil {
		return
	}
	b.doc.Rated = r
	if r.Scored < 5 {
		return
	}
	best := r.Items[0]
	var opts []string
	for _, y := range b.ranked(anime) {
		if len(opts) == 2 {
			break
		}
		k := b.mediaKey("a", y.e)
		if y.e.Score > 0 && int(y.e.Score) <= best.Score-10 && k != best.Media {
			opts = append(opts, b.use(y, "a"))
		}
	}
	if len(opts) < 2 {
		return
	}
	opts = append(opts, best.Media)
	r2 := (b.in.Year + len(best.Media)) % 3
	opts[2], opts[r2] = opts[r2], opts[2]
	b.doc.Games.GuessRated = &wGuessTop{Options: opts, Answer: best.Media}
}

// favGenre is the genre you scored highest on average (3+ scored shows of
// it; 6+ scored shows in all).
func (b *wrappedBuilder) favGenre(anime []*yearEntry) {
	type agg struct {
		sum float64
		ys  []*yearEntry
	}
	by, scored := map[string]*agg{}, 0
	for _, y := range anime {
		if y.e.Score <= 0 || (y.eps == 0 && !y.completed) {
			continue
		}
		scored++
		for _, g := range y.e.Media.Genres {
			a := by[g]
			if a == nil {
				a = &agg{}
				by[g] = a
			}
			a.sum += y.e.Score
			a.ys = append(a.ys, y)
		}
	}
	if scored < 6 {
		return
	}
	// A genre with a handful of shows mustn't beat one you watched a lot
	// of: it needs at least 3 shows and 8% of your scored ones, and its
	// average is pulled towards your overall average by 8 "average" shows
	// (so 3 shows at 100 count for less than 40 shows at 85).
	total := 0.0
	for _, y := range anime {
		if y.e.Score > 0 && (y.eps > 0 || y.completed) {
			total += y.e.Score
		}
	}
	mean := total / float64(scored)
	const prior = 8.0
	minCount := max(3, int(math.Ceil(float64(scored)*0.08)))
	var best string
	avg := func(g string) float64 { return by[g].sum / float64(len(by[g].ys)) }
	rank := func(g string) float64 { n := float64(len(by[g].ys)); return (by[g].sum + prior*mean) / (n + prior) }
	for g, a := range by {
		if len(a.ys) < minCount {
			continue
		}
		if best == "" || rank(g) > rank(best) || rank(g) == rank(best) && (len(a.ys) > len(by[best].ys) || len(a.ys) == len(by[best].ys) && g < best) {
			best = g
		}
	}
	if best == "" {
		return
	}
	ys := by[best].ys
	sort.SliceStable(ys, func(i, j int) bool { return ys[i].e.Score > ys[j].e.Score })
	f := &wFavGenre{Source: srcAniList, Name: best, Score: math.Round(avg(best)*10) / 10, Count: len(ys)}
	for _, y := range ys {
		if len(f.Media) == 3 {
			break
		}
		if b.showable(y) {
			f.Media = append(f.Media, b.use(y, "a"))
		}
	}
	b.doc.FavGenre = f
}

func (b *wrappedBuilder) months() {
	var m wMonths
	m.Source, m.Unit = srcAniList, "episodes"
	for _, a := range b.activities() {
		if a.Type != "ANIME_LIST" || !b.inWindowUnix(a.CreatedAt) {
			continue
		}
		k, f, t := classifyActivity(a)
		if k != "progress" && k != "rewatch" {
			continue
		}
		m.Values[time.Unix(a.CreatedAt, 0).In(b.loc).Month()-1] += t - f + 1
	}
	nonZero := 0
	for i, v := range m.Values {
		if v > 0 {
			nonZero++
		}
		if v > m.Values[m.Best] {
			m.Best = i
		}
	}
	if nonZero >= 3 {
		b.doc.Months = &m
	}
}

func (b *wrappedBuilder) genres(anime []*yearEntry) {
	total, shows := 0.0, 0
	share := map[string]float64{}
	for _, y := range anime {
		if y.minutes <= 0 || len(y.e.Media.Genres) == 0 {
			continue
		}
		shows++
		total += y.minutes
		for _, g := range y.e.Media.Genres {
			share[g] += y.minutes
		}
	}
	if shows < 4 || total <= 0 {
		return
	}
	all := map[string]float64{}
	st := b.in.AniList.Viewer.Statistics.Anime
	if st.MinutesWatched > 0 {
		for _, g := range st.Genres {
			all[g.Genre] = float64(g.MinutesWatched) / float64(st.MinutesWatched)
		}
	}
	gs := &wGenres{Source: srcAniList}
	for g, v := range share {
		gs.Items = append(gs.Items, wGenre{Name: g, Share: round3(v / total), AllTime: round3(all[g])})
	}
	sort.Slice(gs.Items, func(i, j int) bool {
		if gs.Items[i].Share != gs.Items[j].Share {
			return gs.Items[i].Share > gs.Items[j].Share
		}
		return gs.Items[i].Name < gs.Items[j].Name
	})
	gs.Items = gs.Items[:min(5, len(gs.Items))]
	b.doc.Genres = gs
}

func round3(v float64) float64 { return math.Round(v*1000) / 1000 }

func (b *wrappedBuilder) people(anime []*yearEntry) {
	list := b.ranked(anime)
	ppl := &wPeople{Source: srcAniList}

	// Studio: main animation studio of the most shows.
	type agg struct {
		name  string
		count int
		mins  float64
		media []*yearEntry
	}
	studios := map[int]*agg{}
	for _, y := range list {
		for _, e := range y.e.Media.Studios.Edges {
			if !e.IsMain || !e.Node.IsAnimationStudio {
				continue
			}
			s := studios[e.Node.ID]
			if s == nil {
				s = &agg{name: e.Node.Name}
				studios[e.Node.ID] = s
			}
			s.count++
			s.mins += y.minutes
			s.media = append(s.media, y)
		}
	}
	var best *agg
	for _, s := range studios {
		if best == nil || s.count > best.count || s.count == best.count && (s.mins > best.mins || s.mins == best.mins && s.name < best.name) {
			best = s
		}
	}
	if best != nil && best.count >= 2 {
		n := &wNamed{Name: best.name, Count: best.count}
		for _, y := range best.media[:min(3, len(best.media))] {
			n.Media = append(n.Media, b.use(y, "a"))
		}
		ppl.Studio = n
	}

	// Voice actor: Japanese VA heard in the most shows.
	type vaAgg struct {
		p     alPerson
		shows map[int]bool
		mins  float64
		chars []wCharacter
		main  []bool
	}
	vas := map[int]*vaAgg{}
	for _, y := range list {
		c := b.in.AniList.Credits[y.e.Media.ID]
		if c == nil {
			continue
		}
		for _, edge := range c.Characters.Edges {
			for _, va := range edge.VoiceActors {
				v := vas[va.ID]
				if v == nil {
					v = &vaAgg{p: va, shows: map[int]bool{}}
					vas[va.ID] = v
				}
				if v.shows[y.e.Media.ID] {
					continue
				}
				v.shows[y.e.Media.ID] = true
				v.mins += y.minutes
				v.chars = append(v.chars, wCharacter{Name: edge.Node.Name.Full, Media: b.mediaKey("a", y.e)})
				v.main = append(v.main, edge.Role == "MAIN")
			}
		}
	}
	var bv *vaAgg
	for _, v := range vas {
		if bv == nil || len(v.shows) > len(bv.shows) || len(v.shows) == len(bv.shows) && (v.mins > bv.mins || v.mins == bv.mins && v.p.ID < bv.p.ID) {
			bv = v
		}
	}
	if bv != nil && len(bv.shows) >= 2 {
		va := &wVA{Name: bv.p.Name.Full, Image: b.image(fmt.Sprintf("p%d", bv.p.ID), bv.p.Image.Large), Shows: len(bv.shows)}
		// Main roles first, then in watch order.
		idx := make([]int, len(bv.chars))
		for i := range idx {
			idx[i] = i
		}
		sort.SliceStable(idx, func(i, j int) bool { return bv.main[idx[i]] && !bv.main[idx[j]] })
		for _, i := range idx[:min(3, len(idx))] {
			ch := bv.chars[i]
			for _, y := range list {
				if b.mediaKey("a", y.e) == ch.Media {
					b.use(y, "a")
					if c := b.in.AniList.Credits[y.e.Media.ID]; c != nil {
						for _, e := range c.Characters.Edges {
							if e.Node.Name.Full == ch.Name {
								ch.Image = b.image(fmt.Sprintf("c%d", e.Node.ID), e.Node.Image.Large)
								break
							}
						}
					}
					break
				}
			}
			va.Characters = append(va.Characters, ch)
		}
		ppl.VoiceActor = va
	}
	if ppl.Studio != nil || ppl.VoiceActor != nil {
		b.doc.People = ppl
	}
}

func (b *wrappedBuilder) seasons(anime []*yearEntry) {
	list := b.ranked(anime)
	if len(list) < 3 {
		return
	}
	s := &wSeasons{Source: srcAniList}
	type agg struct {
		n    int
		mins float64
		ys   []*yearEntry
	}
	by := map[string]*agg{}
	for _, y := range list {
		m := y.e.Media
		switch {
		case m.SeasonYear == b.in.Year || m.SeasonYear == 0 && m.StartDate.Year == b.in.Year:
			s.Seasonal++
			if m.Season != "" && m.SeasonYear == b.in.Year {
				a := by[m.Season]
				if a == nil {
					a = &agg{}
					by[m.Season] = a
				}
				a.n++
				a.mins += y.minutes
				a.ys = append(a.ys, y)
			}
		case m.StartDate.Year > 0 && m.StartDate.Year < b.in.Year:
			s.Older++
		}
	}
	order := []string{"WINTER", "SPRING", "SUMMER", "FALL"}
	for _, k := range order {
		a := by[k]
		if a == nil {
			continue
		}
		if best := by[s.Season]; s.Season == "" || a.n > best.n || a.n == best.n && a.mins > best.mins {
			s.Season = k
		}
	}
	if s.Season != "" && by[s.Season].n >= 2 {
		a := by[s.Season]
		s.Count = a.n
		for _, y := range a.ys[:min(3, len(a.ys))] {
			s.Media = append(s.Media, b.use(y, "a"))
		}
	} else {
		s.Season = ""
	}
	if s.Seasonal+s.Older >= 3 {
		b.doc.Seasons = s
	}
}

func (b *wrappedBuilder) taste(anime []*yearEntry) {
	type take struct {
		y     *yearEntry
		delta int
	}
	var scored []take
	sum := 0
	for _, y := range anime {
		if y.e.Score <= 0 || y.e.Media.MeanScore <= 0 {
			continue
		}
		d := int(y.e.Score) - y.e.Media.MeanScore
		scored = append(scored, take{y, d})
		sum += d
	}
	if len(scored) < 5 {
		return
	}
	t := &wTaste{Source: srcAniList, Scored: len(scored), MeanDelta: math.Round(float64(sum)/float64(len(scored))*10) / 10}
	sort.SliceStable(scored, func(i, j int) bool {
		ai, aj := abs(scored[i].delta), abs(scored[j].delta)
		if ai != aj {
			return ai > aj
		}
		return scored[i].y.e.Media.ID < scored[j].y.e.Media.ID
	})
	for _, s := range scored {
		if len(t.HotTakes) == 3 || abs(s.delta) < 15 {
			break
		}
		if !b.showable(s.y) {
			continue
		}
		t.HotTakes = append(t.HotTakes, wHotTake{Media: b.use(s.y, "a"), Score: int(s.y.e.Score), Shown: b.shownScore(s.y.e), Average: s.y.e.Media.MeanScore})
	}
	b.doc.Taste = t
}

func abs(v int) int {
	if v < 0 {
		return -v
	}
	return v
}

func (b *wrappedBuilder) finished(anime []*yearEntry) {
	f := &wFinished{Source: srcAniList}
	comp, drop := 0, 0
	dropEst := false
	var done []*yearEntry
	for _, y := range anime {
		if y.completed {
			comp++
			if b.showable(y) {
				done = append(done, y)
			}
		}
		if y.dropped {
			drop++
			dropEst = dropEst || y.dropEst
			if y.e.Progress <= 3 {
				f.QuickDrops++
			}
		}
	}
	if comp+drop < 3 {
		return
	}
	f.Completed = wNum{Value: float64(comp), Source: srcAniList}
	f.Dropped = wNum{Value: float64(drop), Source: srcAniList, Estimate: dropEst}
	sort.SliceStable(done, func(i, j int) bool { return done[i].minutes > done[j].minutes })
	for _, y := range done[:min(3, len(done))] {
		f.Media = append(f.Media, b.use(y, "a"))
	}
	b.doc.Finished = f
}

func (b *wrappedBuilder) manga(manga []*yearEntry) {
	chs := 0
	var list []*yearEntry
	m := &wManga{Source: srcAniList}
	for _, y := range manga {
		chs += y.eps
		if y.eps > 0 && b.showable(y) {
			list = append(list, y)
		}
		if y.started {
			m.Started++
		}
		if y.completed {
			m.Completed++
		}
	}
	if chs < 20 || len(list) == 0 {
		return
	}
	m.Chapters, m.Titles = chs, len(manga)
	sort.SliceStable(list, func(i, j int) bool {
		if list[i].eps != list[j].eps {
			return list[i].eps > list[j].eps
		}
		return list[i].e.Media.ID < list[j].e.Media.ID
	})
	for _, y := range list[:min(5, len(list))] {
		m.Top = append(m.Top, wMangaItem{Media: b.use(y, "m"), Chapters: y.eps})
	}

	// Chapters per month (from activities).
	var months [12]int
	for _, a := range b.activities() {
		if a.Type != "MANGA_LIST" || !b.inWindowUnix(a.CreatedAt) {
			continue
		}
		if k, f, t := classifyActivity(a); k == "progress" || k == "rewatch" {
			months[time.Unix(a.CreatedAt, 0).In(b.loc).Month()-1] += t - f + 1
		}
	}
	nonZero := 0
	for i, v := range months {
		if v > 0 {
			nonZero++
		}
		if v > months[m.BestMonth] {
			m.BestMonth = i
		}
	}
	if nonZero >= 3 {
		m.Months = months[:]
	}

	// Most read genre, by chapters.
	share, titles := map[string]float64{}, 0
	for _, y := range list {
		if len(y.e.Media.Genres) == 0 {
			continue
		}
		titles++
		for _, g := range y.e.Media.Genres {
			share[g] += float64(y.eps)
		}
	}
	if titles >= 3 {
		for g, v := range share {
			if v > share[m.Genre] || v == share[m.Genre] && g < m.Genre {
				m.Genre = g
			}
		}
		m.GenreShare = round3(share[m.Genre] / float64(chs))
	}

	m.Rated = b.ratedList(manga, "m", 3)
	b.doc.Manga = m

	// Guess your chapters.
	if chs >= 50 {
		b.doc.Games.GuessChapters = &wGuessHours{Answer: chs, Max: niceMax(chs * 3), Source: srcAniList}
	}
}

// koushinMedia returns the media key for a show Koushin saw: from the list
// or the public lookup when known, else its recorded title.
func (b *wrappedBuilder) koushinMedia(a stats.YearAnime) string {
	if a.AniID > 0 {
		if al := b.in.AniList; al != nil {
			for i := range al.Anime {
				if al.Anime[i].Media.ID == a.AniID {
					return b.media("a", &al.Anime[i].Media, al.Anime[i].Private)
				}
			}
		}
		if m := b.in.Public[a.AniID]; m != nil {
			return b.media("a", m, false)
		}
	}
	key := "t" + strings.ToLower(strings.Join(strings.Fields(a.Title), " "))
	if len(key) > 80 {
		key = key[:80]
	}
	if b.doc.Media[key] == nil {
		b.doc.Media[key] = &wMedia{Title: a.Title}
	}
	return key
}

// koushinAdult reports whether a show Koushin saw is adult (and hidden).
func (b *wrappedBuilder) koushinHidden(key string) bool {
	m := b.doc.Media[key]
	if m == nil || !m.Adult {
		return false
	}
	return !b.adult
}

func (b *wrappedBuilder) koushin() {
	ky := b.in.Koushin
	if ky == nil {
		return
	}
	since := ""
	if ky.FirstEvent > 0 {
		t := time.UnixMilli(ky.FirstEvent).In(time.FixedZone("", ky.FirstEventTZ*60))
		if t.Year() < b.in.Year {
			since = fmt.Sprintf("%d-01-01", b.in.Year)
		} else if b.win.Contains(t) {
			since = t.Format("2006-01-02")
		}
	}
	if ky.Sessions == 0 && ky.PlaySec < 60 {
		return // nothing watched with Koushin this year
	}
	b.doc.Sources.Koushin.Available = true
	b.doc.Sources.Koushin.TrackingSince = since
	k := &wKoushin{
		Source: srcKoushin, Since: since,
		Hours:    math.Round(ky.PlaySec/360) / 10,
		Episodes: ky.Completed, Shows: len(ky.Anime),
		LateShare: round3(ky.LateShare()), PeakHour: ky.PeakHour(),
	}
	for _, sec := range ky.Days {
		if sec >= 60 {
			k.Days++
		}
	}
	if ky.PlaySec > 0 {
		for h, sec := range ky.Hours {
			k.Clock[h] = round3(sec / ky.PlaySec)
		}
	}
	if s := ky.LongestSitting; s.Sec >= 600 {
		k.LongestSitting = &wSitting{
			Minutes: int(math.Round(s.Sec / 60)), Episodes: s.Completed,
			Date: time.UnixMilli(s.Start).In(time.FixedZone("", s.TZ*60)).Format("2006-01-02"),
		}
	}
	for _, a := range ky.Anime {
		if len(k.Top) == 5 {
			break
		}
		key := b.koushinMedia(a)
		if b.koushinHidden(key) {
			continue
		}
		k.Top = append(k.Top, wTopItem{Media: key, Episodes: a.UniqueEps, Hours: math.Round(a.PlaySec/360) / 10})
	}
	// The opening heard most: at least 3 episodes with it.
	for _, t := range ky.Themes {
		if t.Episodes < 3 || t.Theme.Type != "OP" || t.Theme.Song == "" {
			continue
		}
		key := b.koushinMedia(stats.YearAnime{AniID: t.AniID, Title: t.Title})
		if b.koushinHidden(key) {
			continue
		}
		th := &wTheme{Source: srcAnimeThemes + "+" + srcKoushin, Type: t.Theme.Type, Slug: t.Theme.Slug,
			Song: t.Theme.Song, Artist: t.Theme.Artist, Media: key, Episodes: t.Episodes}
		th.Image = b.artistImage(t.AniID, t.Theme)
		k.Theme = th
		break
	}
	b.habits(k)
	b.doc.Koushin = k
}

var nonAlnum = regexp.MustCompile(`[^\p{L}\p{N}]+`)

func normName(s string) string { return nonAlnum.ReplaceAllString(strings.ToLower(s), "") }

// artistImage finds the performer's photo on AniList: a staff credit of the
// show for the same theme ("Theme Song Performance (OP1)") or with the same
// name. No match → no photo.
func (b *wrappedBuilder) artistImage(aniID int, t stats.ThemeRef) string {
	if b.in.AniList == nil || aniID <= 0 {
		return ""
	}
	c := b.in.AniList.Credits[aniID]
	if c == nil {
		return ""
	}
	artist := normName(t.Artist)
	slug := strings.ToUpper(t.Slug)
	for _, e := range c.Staff.Edges {
		role := strings.ToUpper(e.Role)
		if !strings.Contains(role, "THEME SONG") || e.Node.Image.Large == "" {
			continue
		}
		roleSlug := strings.ReplaceAll(role, " ", "")
		name := normName(e.Node.Name.Full)
		bySlug := slug != "" && strings.Contains(roleSlug, "("+slug+")")
		byName := name != "" && artist != "" && (name == artist || strings.Contains(artist, name) && len(name) >= 4)
		if bySlug || byName {
			if strings.Contains(e.Node.Image.Large, "default") {
				return ""
			}
			return b.image(fmt.Sprintf("p%d", e.Node.ID), e.Node.Image.Large)
		}
	}
	return ""
}

// wrappedCreditIDs returns the media whose credits Wrapped needs: the year's
// most watched shows, plus the show of the opening heard most.
func wrappedCreditIDs(in wrappedInputs) []int {
	seen := map[int]bool{}
	var ids []int
	add := func(id int) {
		if id > 0 && !seen[id] && len(ids) < 100 {
			seen[id] = true
			ids = append(ids, id)
		}
	}
	if in.Koushin != nil {
		for _, t := range in.Koushin.Themes {
			if t.Episodes >= 3 && t.Theme.Type == "OP" {
				add(t.AniID)
				break
			}
		}
	}
	if in.AniList != nil {
		b := &wrappedBuilder{in: in, loc: in.Now.Location(), win: in.Dates.window(in.Year), doc: &wrappedDoc{Media: map[string]*wMedia{}}, images: map[string]string{}, adult: true}
		for _, y := range b.ranked(b.yearEntries(in.AniList.Anime, "a", b.activitiesByMedia())) {
			add(y.e.Media.ID)
		}
	}
	return ids
}

// wrappedAiringIDs returns the shows of ids that may have aired in the year:
// new ones, and ones still being watched (long-running shows).
func wrappedAiringIDs(in wrappedInputs, ids []int) []int {
	want := map[int]bool{}
	for _, e := range in.AniList.Anime {
		if y := e.Media.SeasonYear; e.Media.Format != "MOVIE" && (y == in.Year || y == in.Year-1 && e.Media.Season == "FALL" || e.Media.Episodes == 0) {
			want[e.Media.ID] = true
		}
	}
	var res []int
	for _, id := range ids {
		if want[id] && len(res) < 40 {
			res = append(res, id)
		}
	}
	return res
}

// ---------------------------------------------------------------------------
// Personality
// ---------------------------------------------------------------------------

type labelScore struct {
	l        wLabel
	strength float64
}

func pct(v float64) string { return fmt.Sprintf("%d%%", int(math.Round(v*100))) }

func (b *wrappedBuilder) personality(anime, manga []*yearEntry) {
	var cands []labelScore
	add := func(id, name, line string, value, threshold float64) {
		if threshold > 0 && value >= threshold {
			cands = append(cands, labelScore{wLabel{ID: id, Name: name, Line: line}, value / threshold})
		}
	}

	// Time of day and week: Koushin's playing time when there's enough,
	// else when things were logged on AniList.
	var hours [24]float64
	var weekdays [7]float64
	total, minTotal, what := 0.0, 0.0, ""
	if ky := b.in.Koushin; ky != nil && ky.PlaySec >= 10*3600 {
		hours, weekdays, total, minTotal, what = ky.Hours, ky.Weekdays, ky.PlaySec, 1, "of your watching was"
	} else if al := b.in.AniList; al != nil {
		for i := range al.Activities {
			a := &al.Activities[i]
			if k, _, _ := classifyActivity(a); (k == "progress" || k == "rewatch") && b.inWindowUnix(a.CreatedAt) {
				t := time.Unix(a.CreatedAt, 0).In(b.loc)
				hours[t.Hour()]++
				weekdays[t.Weekday()]++
				total++
			}
		}
		minTotal, what = 60, "of your episodes were logged"
	}
	if total >= minTotal && total > 0 {
		sum := func(from, to int) float64 {
			s := 0.0
			for h := from; h != to; h = (h + 1) % 24 {
				s += hours[h]
			}
			return s
		}
		night, early := sum(22, 5)/total, sum(5, 10)/total
		add("night-owl", "Night Owl", pct(night)+" "+what+" late at night, between 10 pm and 5 am.", night, 0.35)
		add("early-bird", "Morning Person", pct(early)+" "+what+" in the morning, between 5 and 10 am.", early, 0.20)
		weekend := (weekdays[0] + weekdays[6]) / total
		add("weekend-warrior", "Weekend Watcher", pct(weekend)+" "+what+" on Saturdays and Sundays.", weekend, 0.55)
	}

	if b.in.AniList != nil {
		// Completionist: most shows started this year were finished.
		started, done, dropped := 0, 0, 0
		for _, y := range anime {
			if y.started {
				started++
				if y.completed {
					done++
				}
			}
			if y.dropped {
				dropped++
			}
		}
		if started >= 10 && done >= 10 && dropped <= 1 {
			r := float64(done) / float64(started)
			add("completionist", "Completionist", fmt.Sprintf("You finished %d of the %d shows you started.", done, started), r, 0.8)
		}

		// Binge Monster: days with 8+ episodes of one show logged.
		perDay := map[string]int{}
		totalEps := 0
		for _, a := range b.activities() {
			k, f, t := classifyActivity(a)
			if a.Type != "ANIME_LIST" || (k != "progress" && k != "rewatch") || !b.inWindowUnix(a.CreatedAt) || t-f+1 >= 13 {
				continue
			}
			d := time.Unix(a.CreatedAt, 0).In(b.loc).Format("2006-01-02")
			perDay[fmt.Sprintf("%s:%d", d, a.Media.ID)] += t - f + 1
			totalEps += t - f + 1
		}
		bingeDays := map[string]bool{}
		for k, n := range perDay {
			if n >= 8 {
				bingeDays[k[:10]] = true
			}
		}
		if totalEps >= 20 {
			add("binge-monster", "Binge Watcher", fmt.Sprintf("%d days where you watched 8 or more episodes of one show.", len(bingeDays)), float64(len(bingeDays)), 3)
		}

		// Active days: one show vs several.
		showsPerDay := map[string]map[int]bool{}
		for k := range perDay {
			d, id := k[:10], 0
			fmt.Sscanf(k[11:], "%d", &id)
			if showsPerDay[d] == nil {
				showsPerDay[d] = map[int]bool{}
			}
			showsPerDay[d][id] = true
		}
		if len(showsPerDay) >= 30 {
			multi, mono := 0, 0
			for _, s := range showsPerDay {
				if len(s) >= 3 {
					multi++
				}
				if len(s) == 1 {
					mono++
				}
			}
			add("multitasker", "Show Juggler", fmt.Sprintf("%d days with three or more shows on the go.", multi), float64(multi), 20)
			r := float64(mono) / float64(len(showsPerDay))
			add("monogamist", "One at a Time", "On "+pct(r)+" of your anime days, you stuck to a single show.", r, 0.7)
		}

		rewatched := 0
		for _, y := range anime {
			if y.rewatched {
				rewatched++
			}
		}
		add("comfort-rewatcher", "Rewatcher", fmt.Sprintf("You went back to %d shows you'd already seen.", rewatched), float64(rewatched), 2)

		list := b.ranked(anime)
		if len(list) >= 8 {
			years, pops := []int{}, []int{}
			hidden, seasonal := 0, 0
			for _, y := range list {
				if y.e.Media.StartDate.Year > 0 {
					years = append(years, y.e.Media.StartDate.Year)
				}
				pops = append(pops, y.e.Media.Popularity)
				if y.e.Media.Popularity < 10000 {
					hidden++
				}
				if y.e.Media.SeasonYear == b.in.Year {
					seasonal++
				}
			}
			if len(years) >= 8 {
				my := median(years)
				add("time-traveller", "Old-School", fmt.Sprintf("Most of what you watched came out around %d.", my), float64(b.in.Year-my), 15)
			}
			mp := median(pops)
			hiddenShare := float64(hidden) / float64(len(list))
			if hiddenShare >= 0.3 {
				add("hidden-gems", "Niche Taste", fmt.Sprintf("%d of your shows have fewer than 10,000 people on AniList.", hidden), hiddenShare, 0.3)
			} else if mp > 0 && mp < 25000 {
				add("hidden-gems", "Niche Taste", "You mostly watched shows few people on AniList have seen.", 25000/float64(mp), 1)
			}
			add("hype-train", "Always in the Loop", "You watched what everyone else was watching.", float64(mp), 250000)
			sr := float64(seasonal) / float64(len(list))
			add("simulcast", "Seasonal Watcher", fmt.Sprintf("%s of your shows aired in %d, as you watched them.", pct(sr), b.in.Year), sr, 0.6)

			// Genre loyalist.
			if g := b.doc.Genres; g != nil && len(g.Items) > 0 {
				add("genre-loyalist", g.Items[0].Name+" Fan", pct(g.Items[0].Share)+" of your hours had "+g.Items[0].Name+" in them.", g.Items[0].Share, 0.45)
			}
		}

		if t := b.doc.Taste; t != nil && t.Scored >= 10 {
			add("harsh-critic", "Tough Critic", fmt.Sprintf("Your scores were %.0f points below AniList's average.", -t.MeanDelta), -t.MeanDelta, 8)
			add("generous-soul", "Easy to Please", fmt.Sprintf("Your scores were %.0f points above AniList's average.", t.MeanDelta), t.MeanDelta, 8)
		}
		if f := b.doc.Finished; f != nil && f.QuickDrops >= 5 {
			add("three-episode-judge", "Quick to Drop", fmt.Sprintf("You dropped %d shows within three episodes.", f.QuickDrops), float64(f.QuickDrops), 5)
		}

		comps, movies := 0, 0
		for _, y := range anime {
			if y.completed {
				comps++
				if y.e.Media.Format == "MOVIE" {
					movies++
				}
			}
		}
		if comps >= 8 {
			r := float64(movies) / float64(comps)
			add("movie-buff", "Movie Lover", fmt.Sprintf("%d of the %d things you finished were movies.", movies, comps), r, 0.25)
		}

		chs, eps := 0, 0
		for _, y := range manga {
			chs += y.eps
		}
		for _, y := range anime {
			eps += y.eps
		}
		if chs >= 100 {
			v := float64(chs) / 1000
			if eps > 0 {
				v = math.Max(v, float64(chs)/float64(eps)/3)
			}
			add("manga-goblin", "Bookworm", fmt.Sprintf("You read %d manga chapters.", chs), v, 1)
		}
	}

	sort.SliceStable(cands, func(i, j int) bool { return cands[i].strength > cands[j].strength })
	p := &wPersonality{}
	if len(cands) == 0 {
		if b.doc.Numbers == nil && b.doc.Koushin == nil {
			return
		}
		p.Main = wLabel{ID: "explorer", Name: "A Bit of Everything", Line: "No single habit ran your year. You watched whatever you felt like."}
	} else {
		p.Main = cands[0].l
		seen := map[string]bool{p.Main.Name: true}
		for _, c := range cands[1:] {
			if len(p.Also) == 2 {
				break
			}
			if !seen[c.l.Name] {
				seen[c.l.Name] = true
				p.Also = append(p.Also, c.l)
			}
		}
	}
	b.doc.Personality = p
}

func median(v []int) int {
	s := append([]int(nil), v...)
	sort.Ints(s)
	if len(s) == 0 {
		return 0
	}
	return s[len(s)/2]
}

// ---------------------------------------------------------------------------
// Games
// ---------------------------------------------------------------------------

func (b *wrappedBuilder) games() {
	// Guess your hours: AniList's estimate when there are 10+ h, else
	// Koushin's exact hours when there are 5+.
	var g *wGuessHours
	if n := b.doc.Numbers; n != nil && n.Hours != nil && n.Hours.Value >= 10 {
		g = &wGuessHours{Answer: int(n.Hours.Value), Source: srcAniList, Estimate: true}
	} else if k := b.doc.Koushin; k != nil && k.Hours >= 5 {
		g = &wGuessHours{Answer: int(math.Round(k.Hours)), Source: srcKoushin}
	}
	if g != nil {
		g.Max = niceMax(g.Answer * 3)
		b.doc.Games.GuessHours = g
	}
}

// niceMax rounds a slider maximum up to a round number.
func niceMax(v int) int {
	for _, step := range []int{10, 25, 50, 100, 250, 500, 1000} {
		if v <= step*10 {
			return (v + step - 1) / step * step
		}
	}
	return (v + 999) / 1000 * 1000
}
