package stats

import (
	"crypto/rand"
	"encoding/hex"
	"math"
	"sort"
	"strings"
	"time"
)

// Completion rules (kept in one place; the raw measurements are stored too,
// so future versions can re-evaluate history with different rules).
const (
	// CompleteRatio: an episode counts as completed once playback (not a seek)
	// reaches this share of its length. Same threshold as the AniList sync.
	CompleteRatio = 0.80
	// EndRatio: playback reached the very end (credits included).
	EndRatio = 0.95
	// LongPause: a session paused this long ends; resuming starts a new one.
	LongPause = 2 * time.Hour
	// MinSessionSec: sessions with less playing time than this are dropped as noise.
	MinSessionSec = 5.0
	// maxRanges bounds memory for the "which parts were played" coverage map.
	maxRanges = 128
	// MaxSeeks is how many seeks a session keeps positions for.
	MaxSeeks = 64
	// MaxChapters and maxChapterTitle bound the chapter list kept per session.
	MaxChapters     = 32
	maxChapterTitle = 40
)

// Obs is one observation of the player, normally one mpv poll.
type Obs struct {
	Now    time.Time
	Key    string  // identifies the file; a different key starts a new session
	Pos    float64 // playback position, seconds
	Dur    float64 // media length, seconds (0 if unknown yet)
	Speed  float64 // playback speed (0 means 1)
	Paused bool
}

// Meta describes what is being played. It usually arrives a moment after the
// session starts (once the AniList lookup finishes).
type Meta struct {
	AniID       int
	Title       string
	ParsedTitle string
	Episode     string
	EpTitle     string
	TotalEps    int
	Season      int
	Year        int
	Group       string
	Resolution  string
	FileName    string
	Source      string
	Resolved    string
	Rewatch     bool
}

// FileInfo is what the player says about the file itself. It's read once
// per file (not on every poll).
type FileInfo struct {
	Chapters  []Chapter
	AudioLang string
	SubLang   string
	HasSubs   bool
}

type posRange struct{ a, b float64 }

type session struct {
	ws        WatchSession
	key       string
	prev      Obs
	pausedAt  time.Time // when the current pause started (zero while playing)
	ranges    []posRange
	hours     map[int64]float64
	playedAny bool
	seeks     [MaxSeeks][3]float64 // fixed size: recording a seek never allocates
	nSeeks    int
}

// Tracker turns player observations into WatchSessions. It is not safe for
// concurrent use; Koushin drives it from its playback loop goroutine.
type Tracker struct {
	// MaxGap is the most real time credited between two observations when
	// the position can't confirm it (seeks, pauses). Defaults to 2 seconds.
	MaxGap time.Duration

	cur       *session
	metaKey   string
	meta      Meta
	fileKey   string
	file      FileInfo
	themesKey string
	themes    []ThemeRef
	dormant   string // key whose session ended on a long pause; restarts on resume
}

// Active reports whether a session is in progress.
func (t *Tracker) Active() bool { return t.cur != nil }

// Key returns the current session's key ("" if none).
func (t *Tracker) Key() string {
	if t.cur == nil {
		return ""
	}
	return t.cur.key
}

// SetMeta attaches metadata to the session for key (now or when it starts).
func (t *Tracker) SetMeta(key string, m Meta) {
	t.metaKey, t.meta = key, m
	if t.cur != nil && t.cur.key == key {
		applyMeta(&t.cur.ws, m)
	}
}

// MarkSynced records that AniList progress was updated in the current session.
func (t *Tracker) MarkSynced() {
	if t.cur != nil {
		t.cur.ws.Synced = true
	}
}

// SetContext updates flags that apply while they're true at any point of a
// session: watch party role and Discord Rich Presence.
func (t *Tracker) SetContext(partyRole string, rpc bool) {
	if t.cur == nil {
		return
	}
	if partyRole != "" {
		t.cur.ws.Party = partyRole
	}
	if rpc {
		t.cur.ws.RPC = true
	}
}

// SetFileInfo attaches the file's chapters and track languages to the
// session for key (now or when it starts). The slices must not be changed
// afterwards.
func (t *Tracker) SetFileInfo(key string, f FileInfo) {
	f.Chapters = cleanChapters(f.Chapters)
	t.fileKey, t.file = key, f
	if t.cur != nil && t.cur.key == key {
		applyFileInfo(&t.cur.ws, f)
	}
}

// SetThemes attaches the openings/endings of the episode playing as key
// (now or when it starts). The slice must not be changed afterwards.
func (t *Tracker) SetThemes(key string, themes []ThemeRef) {
	t.themesKey, t.themes = key, themes
	if t.cur != nil && t.cur.key == key {
		t.cur.ws.Themes = themes
	}
}

func applyFileInfo(w *WatchSession, f FileInfo) {
	w.Chapters, w.AudioLang, w.SubLang, w.HasSubs = f.Chapters, f.AudioLang, f.SubLang, f.HasSubs
}

// cleanChapters sorts chapters by time and bounds their number and titles.
func cleanChapters(in []Chapter) []Chapter {
	if len(in) == 0 {
		return nil
	}
	out := make([]Chapter, 0, min(len(in), MaxChapters))
	for _, c := range in {
		if len(out) == MaxChapters {
			break
		}
		if c.T < 0 || math.IsNaN(c.T) || math.IsInf(c.T, 0) {
			continue
		}
		title := []rune(strings.TrimSpace(c.Title))
		if len(title) > maxChapterTitle {
			title = title[:maxChapterTitle]
		}
		out = append(out, Chapter{T: round1(c.T), Title: string(title)})
	}
	sort.SliceStable(out, func(i, j int) bool { return out[i].T < out[j].T })
	return out
}

func applyMeta(w *WatchSession, m Meta) {
	w.AniID, w.Title, w.ParsedTitle, w.Episode, w.EpTitle = m.AniID, m.Title, m.ParsedTitle, m.Episode, m.EpTitle
	w.TotalEps, w.Season, w.Year = m.TotalEps, m.Season, m.Year
	w.Group, w.Resolution, w.FileName = m.Group, m.Resolution, m.FileName
	w.Source, w.Resolved = m.Source, m.Resolved
	w.Rewatch = w.Rewatch || m.Rewatch
}

// Observe feeds one observation. If it ends a session (the file changed, or a
// long pause), the finished session is returned.
func (t *Tracker) Observe(o Obs) *WatchSession {
	if o.Key == "" {
		return nil
	}
	var ended *WatchSession
	if t.cur != nil && t.cur.key != o.Key {
		ended = t.finish(t.cur.prev.Now, "file-change")
	}
	if t.cur == nil {
		if o.Paused && t.dormant == o.Key {
			return ended // still paused after a long pause: wait for resume
		}
		t.dormant = ""
		t.start(o)
		return ended
	}
	s := t.cur
	t.step(s, o)
	if o.Paused && !s.pausedAt.IsZero() && o.Now.Sub(s.pausedAt) >= LongPause {
		key := s.key
		ended = t.finish(s.prev.Now, "long-pause") // the pause so far counts as paused time
		t.dormant = key
	}
	return ended
}

// End finishes the current session (player closed, went idle, app exiting...).
func (t *Tracker) End(now time.Time, reason string) *WatchSession {
	t.dormant = ""
	if t.cur == nil {
		return nil
	}
	end := t.cur.prev.Now
	if now.After(end) && now.Sub(end) <= t.maxGap() {
		end = now
	}
	return t.finish(end, reason)
}

// Live returns a copy of the session in progress, as it would be recorded if
// it ended now. Used for crash-recovery checkpoints. Nil if none, or too short.
func (t *Tracker) Live() *WatchSession {
	if t.cur == nil {
		return nil
	}
	w := buildSession(t.cur, t.cur.prev.Now, "recovered")
	return w
}

func (t *Tracker) maxGap() time.Duration {
	if t.MaxGap > 0 {
		return t.MaxGap
	}
	return 2 * time.Second
}

func (t *Tracker) start(o Obs) {
	s := &session{key: o.Key, prev: o, hours: map[int64]float64{}}
	s.ws.ID = newID()
	s.ws.Start = o.Now.UnixMilli()
	s.ws.StartPos = round1(o.Pos)
	s.ws.MaxPos = s.ws.StartPos
	if o.Dur > 0 {
		s.ws.Duration = o.Dur
	}
	if o.Paused {
		s.pausedAt = o.Now
	}
	if t.metaKey == o.Key {
		applyMeta(&s.ws, t.meta)
	}
	if t.fileKey == o.Key {
		applyFileInfo(&s.ws, t.file)
	}
	if t.themesKey == o.Key {
		s.ws.Themes = t.themes
	}
	t.cur = s
}

func (t *Tracker) finish(end time.Time, reason string) *WatchSession {
	s := t.cur
	t.cur = nil
	w := buildSession(s, end, reason)
	if w.PlaySec < MinSessionSec {
		return nil
	}
	return w
}

func buildSession(s *session, end time.Time, reason string) *WatchSession {
	w := s.ws // copy
	w.End = end.UnixMilli()
	if w.End < w.Start {
		w.End = w.Start
	}
	w.EndReason = reason
	w.EndPos = round1(s.prev.Pos)
	if !s.pausedAt.IsZero() && end.After(s.pausedAt) {
		w.PausedSec += end.Sub(s.pausedAt).Seconds() // pause still running at the end
	}
	if w.Duration > 0 {
		var played float64
		for _, r := range s.ranges {
			played += r.b - r.a
		}
		w.Coverage = round3(math.Min(1, played/w.Duration))
		w.Completed = w.MaxPos >= CompleteRatio*w.Duration
		w.ReachedEnd = w.MaxPos >= EndRatio*w.Duration
	}
	w.PlaySec, w.ContentSec, w.PausedSec = round1(w.PlaySec), round1(w.ContentSec), round1(w.PausedSec)
	w.SeekFwdSec, w.SeekBackSec = round1(w.SeekFwdSec), round1(w.SeekBackSec)
	w.Duration = round1(w.Duration)
	if len(s.ranges) > 0 {
		w.Played = make([][2]float64, 0, len(s.ranges))
		for _, r := range s.ranges {
			w.Played = append(w.Played, [2]float64{round1(r.a), round1(r.b)})
		}
	}
	if s.nSeeks > 0 {
		w.Seeks = append([][3]float64(nil), s.seeks[:s.nSeeks]...)
	}
	if len(s.hours) > 0 {
		w.Hours = make([][2]int64, 0, len(s.hours))
		for h, sec := range s.hours {
			if v := int64(math.Round(sec)); v > 0 {
				w.Hours = append(w.Hours, [2]int64{h, v})
			}
		}
		sort.Slice(w.Hours, func(i, j int) bool { return w.Hours[i][0] < w.Hours[j][0] })
	}
	return &w
}

// step accounts for the interval between the previous observation and o.
func (t *Tracker) step(s *session, o Obs) {
	p := s.prev
	dt := o.Now.Sub(p.Now).Seconds()
	if dt <= 0 {
		return
	}
	maxGap := t.maxGap().Seconds()
	w := &s.ws
	if o.Dur > 0 {
		w.Duration = o.Dur
	}
	speed := p.Speed
	if speed <= 0 {
		speed = 1
	}
	speed = math.Min(math.Max(speed, 0.05), 16)
	dpos := o.Pos - p.Pos

	if p.Paused {
		// Paused for this interval. A huge gap (sleep, frozen app) only counts
		// up to maxGap; the pause itself is closed with the real time below.
		if math.Abs(dpos) > 1.5 {
			t.countSeek(s, p, o, dpos, 0)
		}
	} else {
		expected := dt * speed
		tol := 1.5 + 0.1*expected
		var credit float64
		switch {
		case dpos >= -0.75 && dpos <= expected+tol:
			// Natural playback. Credit real time only as far as the position
			// confirms it: sleep/hangs don't move the position, so they don't count.
			adv := math.Max(dpos, 0)
			credit = math.Min(dt, adv/speed+0.6)
			w.ContentSec += adv
			if adv > 0 {
				s.addRange(p.Pos, o.Pos)
				if o.Pos > w.MaxPos {
					w.MaxPos = round1(o.Pos)
				}
			}
		default:
			credit = math.Min(dt, maxGap)
			t.countSeek(s, p, o, dpos, expected)
		}
		if credit > 0 {
			w.PlaySec += credit
			s.playedAny = true
			s.hours[o.Now.UTC().Truncate(time.Hour).Unix()] += credit
		}
		if sp := o.Speed; sp > 0 && !o.Paused {
			if w.SpeedMin == 0 || sp < w.SpeedMin {
				w.SpeedMin = sp
			}
			if sp > w.SpeedMax {
				w.SpeedMax = sp
			}
		}
	}

	switch {
	case !p.Paused && o.Paused:
		w.Pauses++
		s.pausedAt = o.Now
	case p.Paused && !o.Paused:
		if !s.pausedAt.IsZero() {
			gap := o.Now.Sub(s.pausedAt).Seconds()
			// The last interval of a pause may hide a sleep; cap that part.
			lastGap := o.Now.Sub(p.Now).Seconds()
			if lastGap > maxGap {
				gap -= lastGap - maxGap
			}
			w.PausedSec += math.Max(gap, 0)
		}
		s.pausedAt = time.Time{}
	}
	s.prev = o
}

func (t *Tracker) countSeek(s *session, p, o Obs, dpos, expected float64) {
	w := &s.ws
	if s.nSeeks < MaxSeeks {
		// Where the jump started: the position the previous poll plus normal
		// playback since then would have reached (capped by the target).
		from := p.Pos
		if dpos > 0 {
			from = math.Min(p.Pos+expected, o.Pos)
		}
		at := float64(o.Now.UnixMilli()-w.Start) / 1000
		s.seeks[s.nSeeks] = [3]float64{round1(from), round1(o.Pos), round1(math.Max(at, 0))}
		s.nSeeks++
	}
	dur := math.Max(o.Dur, w.Duration)
	if dpos > 0 {
		w.SeeksFwd++
		w.SeekFwdSec += dpos - expected
		return
	}
	if o.Pos <= math.Max(5, 0.03*dur) && p.Pos >= math.Max(60, 0.2*dur) {
		w.Restarts++
		return
	}
	w.SeeksBack++
	w.SeekBackSec += -dpos
}

// addRange records that [a, b] of the media was played, merging overlaps.
func (s *session) addRange(a, b float64) {
	if b <= a {
		return
	}
	// Fast path (normal playback): extend the range a falls into, as long as
	// it doesn't reach the next range. No allocation.
	for i := len(s.ranges) - 1; i >= 0; i-- {
		r := &s.ranges[i]
		if a >= r.a && a <= r.b+1 {
			if b <= r.b {
				return
			}
			if i+1 == len(s.ranges) || b+1 < s.ranges[i+1].a {
				r.b = b
				return
			}
			break
		}
		if a > r.b+1 {
			break
		}
	}
	rs := append(s.ranges, posRange{a, b})
	sort.Slice(rs, func(i, j int) bool { return rs[i].a < rs[j].a })
	out := rs[:1]
	for _, r := range rs[1:] {
		last := &out[len(out)-1]
		if r.a <= last.b+1 { // treat gaps under a second as continuous
			if r.b > last.b {
				last.b = r.b
			}
			continue
		}
		out = append(out, r)
	}
	for len(out) > maxRanges { // merge the two closest ranges
		best, gap := 0, math.Inf(1)
		for i := 0; i+1 < len(out); i++ {
			if g := out[i+1].a - out[i].b; g < gap {
				best, gap = i, g
			}
		}
		out[best].b = out[best+1].b
		out = append(out[:best+1], out[best+2:]...)
	}
	s.ranges = out
}

func newID() string {
	var b [8]byte
	_, _ = rand.Read(b[:])
	return hex.EncodeToString(b[:])
}

func round1(f float64) float64 { return math.Round(f*10) / 10 }
func round3(f float64) float64 { return math.Round(f*1000) / 1000 }
