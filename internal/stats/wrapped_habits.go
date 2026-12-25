package stats

// wrapped_habits.go: the detailed part of Koushin's numbers for one year:
// when, how fast and in what way things were watched. Everything comes from
// recorded events; a field stays empty when there's nothing to say.

import (
	"math"
	"sort"
	"strings"
	"time"
)

// YearEpisode names one episode of the year.
type YearEpisode struct {
	Key     string  `json:"key"` // AnimeKey
	AniID   int     `json:"ani,omitempty"`
	Title   string  `json:"title"`
	Episode string  `json:"ep,omitempty"`
	At      int64   `json:"at,omitempty"` // unix ms
	TZ      int     `json:"tz,omitempty"`
	Count   int     `json:"count,omitempty"` // times, for repeated things
	Value   float64 `json:"value,omitempty"` // speed or position, see where it's used
}

// Local returns At in the zone it was recorded in.
func (e YearEpisode) Local() time.Time {
	return time.UnixMilli(e.At).In(time.FixedZone("", e.TZ*60))
}

// NameCount is a name with how often it came up.
type NameCount struct {
	Name  string `json:"name"`
	Count int    `json:"count"`
}

// YearHabits are the details behind Koushin's own Wrapped pages.
type YearHabits struct {
	// DetailSince is the first session with 0.3.5's details (seek positions,
	// openings, audio language); unix ms, 0 if none.
	DetailSince   int64 `json:"detailSince,omitempty"`
	DetailSinceTZ int   `json:"detailSinceTZ,omitempty"`

	LatestNight *YearEpisode `json:"latestNight,omitempty"` // latest end of a viewing between 22:00 and 08:00

	BiggestDay      string  `json:"biggestDay,omitempty"` // local date with the most completed episodes
	BiggestDayCount int     `json:"biggestDayCount,omitempty"`
	BiggestDaySec   float64 `json:"biggestDaySec,omitempty"`
	StreakDays      int     `json:"streakDays,omitempty"` // most days in a row with anime
	StreakFrom      string  `json:"streakFrom,omitempty"`
	MostInSitting   int     `json:"mostInSitting,omitempty"` // most completed episodes in one sitting

	SpedUp   int          `json:"spedUp,omitempty"`   // viewings watched faster than 1x
	SavedSec float64      `json:"savedSec,omitempty"` // time saved in those
	Fastest  *YearEpisode `json:"fastest,omitempty"`  // Value = average speed over the viewing

	Pauses      int     `json:"pauses,omitempty"`
	SeeksFwd    int     `json:"seeksFwd,omitempty"`
	SeeksBack   int     `json:"seeksBack,omitempty"`
	SeekFwdSec  float64 `json:"seekFwdSec,omitempty"`
	SeekBackSec float64 `json:"seekBackSec,omitempty"`

	// Rewound are the scenes gone back to 2+ times, most first (Value =
	// position in seconds). Rewatched are episodes completed 2+ times.
	Rewound   []YearEpisode `json:"rewound,omitempty"`
	Rewatched []YearEpisode `json:"rewatched,omitempty"`

	Filler      int         `json:"filler,omitempty"` // known filler episodes completed
	FillerShows []YearAnime `json:"fillerShows,omitempty"`
	AudioJaSec  float64     `json:"audioJaSec,omitempty"` // playing time with Japanese audio
	AudioOther  float64     `json:"audioOther,omitempty"` // ...with other tagged audio
	Resolutions []NameCount `json:"resolutions,omitempty"`
	PartyShows  []YearAnime `json:"partyShows,omitempty"` // watched in parties, most time first
	Hosted      int         `json:"hosted,omitempty"`
	Joined      int         `json:"joined,omitempty"`
	PartyPeak   int         `json:"partyPeak,omitempty"` // most viewers at once
	LongestSec  float64     `json:"longestParty,omitempty"`
	Syncs       int         `json:"syncs,omitempty"` // AniList updates that worked
	Fixes       int         `json:"fixes,omitempty"` // matches corrected by hand
	Updates     int         `json:"updates,omitempty"`
}

const (
	rewindMerge   = 5.0  // back-seeks this close together (real seconds) are one rewind
	rewindSameSec = 10.0 // rewinds landing this close together are the same scene
	rewindMinSec  = 3.0  // shorter corrections aren't rewinds
	rewindMinPos  = 30.0 // going back to the very start is starting over
)

// yearHabits collects YearHabits while BuildKoushinYear walks the events.
type yearHabits struct {
	h          YearHabits
	lateness   int // minutes after 12:00 of LatestNight
	dayEps     map[string]int
	rewinds    map[string][]YearEpisode // episode key -> landings
	completed  map[string]*YearEpisode
	filler     map[string]bool
	fillerShow map[string]*YearAnime
	partyShow  map[string]*YearAnime
	res        map[string]int
}

func newYearHabits() *yearHabits {
	return &yearHabits{
		dayEps: map[string]int{}, rewinds: map[string][]YearEpisode{}, completed: map[string]*YearEpisode{},
		filler: map[string]bool{}, fillerShow: map[string]*YearAnime{}, partyShow: map[string]*YearAnime{},
		res: map[string]int{},
	}
}

func bumpAnime(m map[string]*YearAnime, key string, ws *WatchSession) *YearAnime {
	a := m[key]
	if a == nil {
		a = &YearAnime{Key: key, AniID: ws.AniID, Title: firstNonEmpty(ws.Title, ws.ParsedTitle)}
		m[key] = a
	}
	a.PlaySec += ws.PlaySec
	a.Sessions++
	if ws.Completed {
		a.Completed++
	}
	return a
}

// watch adds one viewing (not a glimpse) that belongs to the window.
func (y *yearHabits) watch(ws *WatchSession, tz int, key string) {
	h := &y.h
	loc := time.FixedZone("", tz*60)
	end := time.UnixMilli(ws.End).In(loc)
	epKey := key + ":" + ws.Episode
	ep := YearEpisode{Key: key, AniID: ws.AniID, Title: firstNonEmpty(ws.Title, ws.ParsedTitle), Episode: ws.Episode, At: ws.End, TZ: tz}

	if len(ws.Played) > 0 && (h.DetailSince == 0 || ws.Start < h.DetailSince) {
		h.DetailSince, h.DetailSinceTZ = ws.Start, tz
	}
	if hr := end.Hour(); hr >= 22 || hr < 8 {
		if late := (hr+12)%24*60 + end.Minute(); h.LatestNight == nil || late > y.lateness {
			e := ep
			h.LatestNight, y.lateness = &e, late
		}
	}
	if ws.Completed {
		y.dayEps[end.Format("2006-01-02")]++
	}

	if ws.PlaySec > 0 && ws.ContentSec > ws.PlaySec*speedUpRatio {
		h.SpedUp++
		h.SavedSec += ws.ContentSec - ws.PlaySec
		// The average over the viewing: a short tap to 3x isn't a speed record.
		if v := math.Round(ws.ContentSec/ws.PlaySec*100) / 100; ws.PlaySec >= 120 && (h.Fastest == nil || v > h.Fastest.Value) {
			e := ep
			e.Value = v
			h.Fastest = &e
		}
	}

	h.Pauses += ws.Pauses
	h.SeeksFwd += ws.SeeksFwd
	h.SeeksBack += ws.SeeksBack
	h.SeekFwdSec += ws.SeekFwdSec
	h.SeekBackSec += ws.SeekBackSec
	for _, pos := range rewindLandings(ws.Seeks) {
		e := ep
		e.Value = pos
		y.rewinds[epKey] = append(y.rewinds[epKey], e)
	}

	if ws.Completed && ws.Episode != "" {
		c := y.completed[epKey]
		if c == nil {
			e := ep
			c = &e
			y.completed[epKey] = c
		}
		c.Count++
		if ws.Filler != nil && *ws.Filler && !y.filler[epKey] {
			y.filler[epKey] = true
			h.Filler++
			bumpAnime(y.fillerShow, key, ws)
		}
	}

	if l := strings.ToLower(strings.TrimSpace(ws.AudioLang)); l != "" && l != "und" {
		if l == "ja" || l == "jp" || l == "jpn" || strings.HasPrefix(l, "ja-") {
			h.AudioJaSec += ws.PlaySec
		} else {
			h.AudioOther += ws.PlaySec
		}
	}
	if ws.Completed {
		if ws.Resolution != "" {
			y.res[ws.Resolution]++
		}
	}
	if ws.Party != "" {
		bumpAnime(y.partyShow, key, ws)
	}
}

// event adds an event other than a viewing.
func (y *yearHabits) event(e *Event) {
	h := &y.h
	switch e.Kind {
	case KindPartyEnd:
		if e.Party != nil {
			if e.Party.Role == "host" {
				h.Hosted++
			} else {
				h.Joined++
			}
			h.PartyPeak = max(h.PartyPeak, e.Party.PeakViewers)
			h.LongestSec = math.Max(h.LongestSec, e.Party.Sec)
		}
	case KindAniListSync:
		if e.AniList != nil && e.AniList.OK {
			h.Syncs++
		}
	case KindAniListFix:
		h.Fixes++
	case KindUpdateInstall:
		if e.Update != nil && e.Update.Result == "installed" {
			h.Updates++
		}
	}
}

// finish works out the results that need the whole year.
func (y *yearHabits) finish(days map[string]float64, w YearWindow) YearHabits {
	h := y.h
	for d, n := range y.dayEps {
		if !dateInWindow(d, w) {
			continue
		}
		sec := days[d]
		if n > h.BiggestDayCount || n == h.BiggestDayCount && (sec > h.BiggestDaySec || sec == h.BiggestDaySec && d < h.BiggestDay) {
			h.BiggestDay, h.BiggestDayCount, h.BiggestDaySec = d, n, sec
		}
	}
	h.StreakDays, h.StreakFrom = longestStreak(days)

	for _, list := range y.rewinds {
		if e, ok := busiestScene(list); ok {
			h.Rewound = append(h.Rewound, e)
		}
	}
	sortEpisodes(h.Rewound)
	h.Rewound = h.Rewound[:min(5, len(h.Rewound))]
	for _, e := range y.completed {
		if e.Count >= 2 {
			h.Rewatched = append(h.Rewatched, *e)
		}
	}
	sortEpisodes(h.Rewatched)
	h.Rewatched = h.Rewatched[:min(5, len(h.Rewatched))]

	h.FillerShows = sortedAnime(y.fillerShow, func(a YearAnime) float64 { return float64(a.Completed) })
	h.PartyShows = sortedAnime(y.partyShow, func(a YearAnime) float64 { return a.PlaySec })
	h.Resolutions = topNames(y.res)
	return h
}

// rewindLandings returns where each rewind of a session ended up. Quick
// presses in a row are one rewind.
func rewindLandings(seeks [][3]float64) []float64 {
	var out []float64
	for i := 0; i < len(seeks); i++ {
		s := seeks[i]
		if s[1] >= s[0] {
			continue
		}
		from, to, at := s[0], s[1], s[2]
		for i+1 < len(seeks) && seeks[i+1][1] < seeks[i+1][0] && seeks[i+1][2]-at <= rewindMerge {
			i++
			to, at = seeks[i][1], seeks[i][2]
		}
		if from-to >= rewindMinSec && to >= rewindMinPos {
			out = append(out, to)
		}
	}
	return out
}

// busiestScene finds the spot of an episode most rewinds landed on.
func busiestScene(list []YearEpisode) (YearEpisode, bool) {
	sort.Slice(list, func(i, j int) bool { return list[i].Value < list[j].Value })
	best, from := 0, 0
	for i, j := 0, 0; j < len(list); j++ {
		for list[j].Value-list[i].Value > rewindSameSec {
			i++
		}
		if j-i+1 > best {
			best, from = j-i+1, i
		}
	}
	if best < 2 {
		return YearEpisode{}, false
	}
	e := list[from]
	e.Count = best
	return e, true
}

// longestStreak returns the most days in a row with at least a minute played.
func longestStreak(days map[string]float64) (n int, from string) {
	var ds []string
	for d, sec := range days {
		if sec >= 60 {
			ds = append(ds, d)
		}
	}
	sort.Strings(ds)
	run, start := 0, ""
	var prev time.Time
	for _, d := range ds {
		t, err := time.Parse("2006-01-02", d)
		if err != nil {
			continue
		}
		if run == 0 || !t.Equal(prev.AddDate(0, 0, 1)) {
			run, start = 0, d
		}
		run++
		prev = t
		if run > n {
			n, from = run, start
		}
	}
	return n, from
}

// sortEpisodes puts the highest count first, then the earliest.
func sortEpisodes(l []YearEpisode) {
	sort.Slice(l, func(i, j int) bool {
		if l[i].Count != l[j].Count {
			return l[i].Count > l[j].Count
		}
		if l[i].At != l[j].At {
			return l[i].At < l[j].At
		}
		return l[i].Key+l[i].Episode < l[j].Key+l[j].Episode
	})
}

func sortedAnime(m map[string]*YearAnime, by func(YearAnime) float64) []YearAnime {
	var l []YearAnime
	for _, a := range m {
		l = append(l, *a)
	}
	sort.Slice(l, func(i, j int) bool {
		if a, b := by(l[i]), by(l[j]); a != b {
			return a > b
		}
		return l[i].Key < l[j].Key
	})
	return l[:min(5, len(l))]
}

func topNames(m map[string]int) []NameCount {
	var l []NameCount
	for k, n := range m {
		l = append(l, NameCount{k, n})
	}
	sort.Slice(l, func(i, j int) bool {
		if l[i].Count != l[j].Count {
			return l[i].Count > l[j].Count
		}
		return l[i].Name < l[j].Name
	})
	return l[:min(3, len(l))]
}
