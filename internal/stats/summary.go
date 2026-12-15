package stats

import (
	"fmt"
	"sort"
	"strings"
	"time"
)

// SummaryVersion is the aggregation logic version. If it differs from a saved
// snapshot, the summary is rebuilt from the journal (so new statistics are
// computed for all past history automatically).
const SummaryVersion = 2 // 2: watch party companions

// Thresholds used by the aggregation. Changing them and bumping
// SummaryVersion re-computes every statistic from the full history.
const (
	GlimpseSec   = 30.0             // sessions shorter than this are "glimpses", not viewings
	SittingGap   = 30 * time.Minute // a gap longer than this starts a new sitting
	MarathonEps  = 3                // completed episodes in one sitting = a marathon
	RevisitGap   = 30 * 24 * time.Hour
	StreakMinSec = 60.0 // playing time needed for a day to count towards a streak
	speedUpRatio = 1.05
)

// Summary holds aggregate statistics, built by applying journal events in
// order. Field names are part of the snapshot format: add, don't rename.
type Summary struct {
	Version    int    `json:"version"`
	LastSeq    uint64 `json:"lastSeq"`
	LastEventT int64  `json:"lastT"`

	All       Totals                        `json:"all"`
	Years     map[int]*Totals               `json:"years"`
	Days      map[string]*Day               `json:"days"` // local date "2006-01-02"
	Anime     map[string]*AnimeStats        `json:"anime"`
	Episodes  map[string]*EpisodeStats      `json:"episodes"`
	YearAnime map[int]map[string]*AnimeYear `json:"yearAnime"`
	Hours     [24]float64                   `json:"hours"`    // local hour of day -> seconds played
	Weekdays  [7]float64                    `json:"weekdays"` // Sunday=0 -> seconds played
	Groups    map[string]int                `json:"groups"`   // release group -> completed episodes
	Sources   map[string]int                `json:"sources"`  // local/stream/party -> sessions
	Records   Records                       `json:"records"`
	App       AppStats                      `json:"app"`
	AniList   AniListStats                  `json:"anilist"`
	Party     PartyStats                    `json:"party"`
	Manga     MangaStats                    `json:"manga"`
	Settings  map[string]int                `json:"settings"` // setting key -> times changed
	Features  map[string]int                `json:"features"`
	Updates   UpdateStats                   `json:"updates"`
	Filler    FillerStats                   `json:"filler"`
	People    map[int]*PersonStats          `json:"people"` // AniList user ID -> time spent together in watch parties

	Sitting Sitting `json:"sitting"` // in-progress sitting (internal state)
}

// Totals are counters kept for all time and for each year.
type Totals struct {
	PlaySec       float64 `json:"play"`
	ContentSec    float64 `json:"content"`
	PausedSec     float64 `json:"paused"`
	Sessions      int     `json:"sessions"`      // viewings (glimpses excluded)
	Glimpses      int     `json:"glimpses"`      // sessions under GlimpseSec
	Completed     int     `json:"completed"`     // completed episode viewings
	Partial       int     `json:"partial"`       // viewings that stopped before CompleteRatio
	Rewatched     int     `json:"rewatched"`     // completions of an episode already completed before (Koushin history)
	ListRewatched int     `json:"listRewatched"` // completions while AniList had the show Completed/Repeating
	RewatchSec    float64 `json:"rewatchSec"`
	Restarts      int     `json:"restarts"`
	Pauses        int     `json:"pauses"`
	Seeks         int     `json:"seeks"`
	SkippedSec    float64 `json:"skippedSec"` // forward seeking
	SpeedUp       int     `json:"speedUp"`    // viewings watched faster than 1x
	PartySessions int     `json:"partySessions"`
	PartySec      float64 `json:"partySec"`
	Marathons     int     `json:"marathons"`
	Sittings      int     `json:"sittings"`
	Chapters      int     `json:"chapters"`
	MangaSessions int     `json:"mangaSessions"`
	MangaSec      float64 `json:"mangaSec"`
	Launches      int     `json:"launches"`
	AppSec        float64 `json:"appSec"`
	Syncs         int     `json:"syncs"`
}

// Day is one local calendar day.
type Day struct {
	PlaySec   float64  `json:"play,omitempty"`
	Sessions  int      `json:"sessions,omitempty"`
	Completed int      `json:"completed,omitempty"`
	Anime     []string `json:"anime,omitempty"` // anime keys watched
	AppSec    float64  `json:"app,omitempty"`
	Launches  int      `json:"launches,omitempty"`
	Chapters  int      `json:"chapters,omitempty"`
	MangaSec  float64  `json:"manga,omitempty"`
	PartySec  float64  `json:"party,omitempty"`
}

// AnimeStats are all-time totals per anime (key: "a<AniList ID>" or "t<title>").
type AnimeStats struct {
	AniID      int     `json:"ani,omitempty"`
	Title      string  `json:"title"`
	TotalEps   int     `json:"total,omitempty"`
	PlaySec    float64 `json:"play"`
	ContentSec float64 `json:"content"`
	Sessions   int     `json:"sessions"`
	Completed  int     `json:"completed"`
	Rewatched  int     `json:"rewatched"`
	UniqueEps  int     `json:"uniqueEps"` // distinct episodes completed
	Visits     int     `json:"visits"`    // separate periods of watching (RevisitGap apart)
	First      int64   `json:"first"`
	Last       int64   `json:"last"`
}

// AnimeYear is per-anime totals for one year.
type AnimeYear struct {
	PlaySec   float64 `json:"play"`
	Sessions  int     `json:"sessions"`
	Completed int     `json:"completed"`
	UniqueEps int     `json:"uniqueEps"` // first completions of an episode this year
	Rewatched int     `json:"rewatched"`
}

// EpisodeStats per episode (key: anime key + ":" + episode).
type EpisodeStats struct {
	Anime     string  `json:"anime"`
	Episode   string  `json:"ep"`
	Sessions  int     `json:"sessions"`
	Completed int     `json:"completed"`
	PlaySec   float64 `json:"play"`
	First     int64   `json:"first"`
	Last      int64   `json:"last"`
}

// Ref points at a memorable session or moment.
type Ref struct {
	T       int64   `json:"t,omitempty"`
	ID      string  `json:"id,omitempty"`
	Title   string  `json:"title,omitempty"`
	Episode string  `json:"ep,omitempty"`
	Sec     float64 `json:"sec,omitempty"`
	Count   int     `json:"count,omitempty"`
	Date    string  `json:"date,omitempty"`
}

// Records are personal bests and firsts.
type Records struct {
	FirstWatch          Ref `json:"firstWatch"`
	LastWatch           Ref `json:"lastWatch"`
	LongestSession      Ref `json:"longestSession"`
	ShortestViewing     Ref `json:"shortestViewing"`
	LongestSitting      Ref `json:"longestSitting"`      // Sec = playing time, Count = completed eps
	MostEpisodesSitting Ref `json:"mostEpisodesSitting"` //
	MostEpisodesDay     Ref `json:"mostEpisodesDay"`
	MostTimeDay         Ref `json:"mostTimeDay"`
	MostAnimeDay        Ref `json:"mostAnimeDay"`
	FastestSpeed        Ref `json:"fastestSpeed"` // Sec = speed
}

// Sitting is a run of sessions with gaps under SittingGap (internal state).
type Sitting struct {
	Start     int64   `json:"start,omitempty"`
	LastEnd   int64   `json:"lastEnd,omitempty"`
	Sec       float64 `json:"sec,omitempty"`
	Completed int     `json:"completed,omitempty"`
	Marathon  bool    `json:"marathon,omitempty"`
}

// AppStats are about Koushin itself.
type AppStats struct {
	FirstLaunch  int64            `json:"firstLaunch"`
	Launches     int              `json:"launches"`
	Autostarts   int              `json:"autostarts"`
	CleanStops   int              `json:"cleanStops"`
	UncleanStops int              `json:"uncleanStops"` // crashes, power loss, forced shutdowns
	UptimeSec    float64          `json:"uptimeSec"`    // awake time running
	MpvSec       float64          `json:"mpvSec"`       // part of uptime with mpv connected
	LongestRun   Ref              `json:"longestRun"`
	ShortestRun  Ref              `json:"shortestRun"`
	LaunchHours  [24]int          `json:"launchHours"`
	Sleeps       int              `json:"sleeps"`
	SleepSec     float64          `json:"sleepSec"`
	MpvConnects  int              `json:"mpvConnects"`
	Updates      int              `json:"updates"` // version changes seen at launch
	LastVersion  string           `json:"lastVersion"`
	Versions     map[string]int64 `json:"versions"` // version -> first launch with it
}

// AniListStats are about the AniList integration.
type AniListStats struct {
	MatchAuto     int            `json:"matchAuto"`
	MatchManual   int            `json:"matchManual"` // via a saved "Select correct anime" choice
	MatchFailed   int            `json:"matchFailed"`
	Fixes         int            `json:"fixes"` // "Select correct anime" corrections
	Syncs         int            `json:"syncs"`
	SyncFails     int            `json:"syncFails"`
	PartySyncs    int            `json:"partySyncs"`
	StatusChanges map[string]int `json:"statusChanges"` // "CURRENT>COMPLETED" -> count
	Completions   int            `json:"completions"`   // syncs that completed a show
	RateLimits    int            `json:"rateLimits"`
	RateWaitSec   float64        `json:"rateWaitSec"`
	Logins        int            `json:"logins"`
	Logouts       int            `json:"logouts"`
	Users         map[int]int64  `json:"users"` // AniList user ID -> first seen
}

// PartyStats are about watch parties (this user's side only).
type PartyStats struct {
	Hosted      int     `json:"hosted"`
	Joined      int     `json:"joined"`
	Failed      int     `json:"failed"`
	TotalSec    float64 `json:"totalSec"`
	Longest     Ref     `json:"longest"`
	Reconnects  int     `json:"reconnects"`
	PeakViewers int     `json:"peakViewers"`
}

// MangaStats are about Suwayomi reading.
type MangaStats struct {
	Titles  map[string]*MangaTitle `json:"titles"` // key: "s<Suwayomi ID>"
	Longest Ref                    `json:"longest"`
}

// MangaTitle is per-manga reading totals.
type MangaTitle struct {
	AniID     int             `json:"ani,omitempty"`
	Title     string          `json:"title"`
	Chapters  map[string]bool `json:"chapters"` // distinct chapters read
	Reads     int             `json:"reads"`    // chapter reads, re-reads included
	Sessions  int             `json:"sessions"`
	ActiveSec float64         `json:"sec"`
	First     int64           `json:"first"`
	Last      int64           `json:"last"`
}

// UpdateStats are about the built-in updater.
type UpdateStats struct {
	Checks       int `json:"checks"`
	ManualChecks int `json:"manualChecks"`
	Available    int `json:"available"`
	Failed       int `json:"failed"`
	Declined     int `json:"declined"`
	Installed    int `json:"installed"`
}

// FillerStats are about filler warnings and filler episodes watched.
// PersonStats is time spent with someone in watch parties (only people who
// shared their AniList account).
type PersonStats struct {
	Name      string              `json:"name"`
	PlaySec   float64             `json:"play"`      // watching together (playing time while both in the room)
	Sessions  int                 `json:"sessions"`  // viewings together (glimpses excluded)
	Completed int                 `json:"completed"` // episodes completed together
	Parties   int                 `json:"parties"`
	RoomSec   float64             `json:"room"`   // in the same room, playing or not
	Hosted    int                 `json:"hosted"` // parties they hosted that you joined
	First     int64               `json:"first"`
	Last      int64               `json:"last"`
	Years     map[int]*PersonYear `json:"years"`
}

type PersonYear struct {
	PlaySec   float64 `json:"play"`
	Sessions  int     `json:"sessions"`
	Completed int     `json:"completed"`
	Parties   int     `json:"parties"`
	RoomSec   float64 `json:"room"`
}

func (s *Summary) person(c Companion, t int64, year int) (*PersonStats, *PersonYear) {
	p := s.People[c.ID]
	if p == nil {
		p = &PersonStats{First: t}
		s.People[c.ID] = p
	}
	if c.Name != "" {
		p.Name = c.Name
	}
	if t > p.Last {
		p.Last = t
	}
	if t < p.First {
		p.First = t
	}
	if p.Years == nil {
		p.Years = map[int]*PersonYear{}
	}
	py := p.Years[year]
	if py == nil {
		py = &PersonYear{}
		p.Years[year] = py
	}
	return p, py
}

// TopPeople returns the AniList user IDs you watched the most with (year 0 =
// all time), most playing time first.
func (s *Summary) TopPeople(year, n int) []int {
	type kv struct {
		id  int
		sec float64
	}
	var list []kv
	for id, p := range s.People {
		sec := p.PlaySec
		if year != 0 {
			sec = 0
			if py := p.Years[year]; py != nil {
				sec = py.PlaySec
			}
		}
		if sec > 0 {
			list = append(list, kv{id, sec})
		}
	}
	sort.Slice(list, func(i, j int) bool {
		if list[i].sec != list[j].sec {
			return list[i].sec > list[j].sec
		}
		return list[i].id < list[j].id
	})
	out := make([]int, 0, min(n, len(list)))
	for i := 0; i < len(list) && i < n; i++ {
		out = append(out, list[i].id)
	}
	return out
}

type FillerStats struct {
	Warnings      int     `json:"warnings"`
	FillerWatched int     `json:"watched"` // completed viewings of known filler
	FillerSec     float64 `json:"sec"`
}

// NewSummary returns an empty summary.
func NewSummary() *Summary {
	s := &Summary{Version: SummaryVersion}
	s.init()
	return s
}

// init makes sure every map exists (snapshots may omit empty ones).
func (s *Summary) init() {
	if s.Years == nil {
		s.Years = map[int]*Totals{}
	}
	if s.Days == nil {
		s.Days = map[string]*Day{}
	}
	if s.Anime == nil {
		s.Anime = map[string]*AnimeStats{}
	}
	if s.Episodes == nil {
		s.Episodes = map[string]*EpisodeStats{}
	}
	if s.YearAnime == nil {
		s.YearAnime = map[int]map[string]*AnimeYear{}
	}
	if s.Groups == nil {
		s.Groups = map[string]int{}
	}
	if s.Sources == nil {
		s.Sources = map[string]int{}
	}
	if s.Settings == nil {
		s.Settings = map[string]int{}
	}
	if s.Features == nil {
		s.Features = map[string]int{}
	}
	if s.App.Versions == nil {
		s.App.Versions = map[string]int64{}
	}
	if s.AniList.StatusChanges == nil {
		s.AniList.StatusChanges = map[string]int{}
	}
	if s.AniList.Users == nil {
		s.AniList.Users = map[int]int64{}
	}
	if s.Manga.Titles == nil {
		s.Manga.Titles = map[string]*MangaTitle{}
	}
	if s.People == nil {
		s.People = map[int]*PersonStats{}
	}
	for _, m := range s.Manga.Titles {
		if m.Chapters == nil {
			m.Chapters = map[string]bool{}
		}
	}
}

// AnimeKey identifies a show: its AniList ID, or its normalised title.
func AnimeKey(aniID int, title string) string {
	if aniID > 0 {
		return fmt.Sprintf("a%d", aniID)
	}
	t := strings.ToLower(strings.Join(strings.Fields(title), " "))
	if t == "" {
		return ""
	}
	return "t" + t
}

func (s *Summary) year(y int) *Totals {
	t := s.Years[y]
	if t == nil {
		t = &Totals{}
		s.Years[y] = t
	}
	return t
}

func (s *Summary) day(date string) *Day {
	d := s.Days[date]
	if d == nil {
		d = &Day{}
		s.Days[date] = d
	}
	return d
}

// both applies fn to the all-time totals and to one year's totals.
func (s *Summary) both(year int, fn func(*Totals)) {
	fn(&s.All)
	fn(s.year(year))
}

// Apply folds one event into the summary. Events must be applied in Seq
// order; already-applied events are ignored.
func (s *Summary) Apply(e *Event) {
	if e.Seq != 0 && e.Seq <= s.LastSeq {
		return
	}
	if e.Seq > s.LastSeq {
		s.LastSeq = e.Seq
	}
	if e.T > s.LastEventT {
		s.LastEventT = e.T
	}
	loc := time.FixedZone("", e.TZ*60)
	at := time.UnixMilli(e.T).In(loc)
	y, date := at.Year(), at.Format("2006-01-02")

	switch e.Kind {
	case KindWatch:
		if e.Watch != nil {
			s.applyWatch(e.Watch, loc)
		}

	case KindAppStart:
		a := e.App
		if a == nil {
			break
		}
		s.App.Launches++
		if a.Autostart {
			s.App.Autostarts++
		}
		if s.App.FirstLaunch == 0 {
			s.App.FirstLaunch = e.T
		}
		s.App.LaunchHours[at.Hour()]++
		if a.Version != "" {
			if s.App.LastVersion != "" && s.App.LastVersion != a.Version {
				s.App.Updates++
			}
			s.App.LastVersion = a.Version
			if _, ok := s.App.Versions[a.Version]; !ok {
				s.App.Versions[a.Version] = e.T
			}
		}
		s.both(y, func(t *Totals) { t.Launches++ })
		s.day(date).Launches++

	case KindAppStop, KindAppUnclean:
		a := e.App
		if a == nil {
			break
		}
		if e.Kind == KindAppStop {
			s.App.CleanStops++
		} else {
			s.App.UncleanStops++
		}
		s.App.UptimeSec += a.Sec
		s.App.MpvSec += a.MpvSec
		run := Ref{T: a.Start, ID: a.SessionID, Sec: a.Sec}
		if a.Sec > s.App.LongestRun.Sec {
			s.App.LongestRun = run
		}
		if a.Sec > 0 && (s.App.ShortestRun.Sec == 0 || a.Sec < s.App.ShortestRun.Sec) {
			s.App.ShortestRun = run
		}
		for d, sec := range a.Days {
			s.day(d).AppSec += sec
			if dy, err := time.Parse("2006-01-02", d); err == nil {
				s.year(dy.Year()).AppSec += sec
			}
			s.All.AppSec += sec
		}

	case KindSleep:
		s.App.Sleeps++
		if e.App != nil {
			s.App.SleepSec += e.App.Sec
		}

	case KindMpvConnect:
		s.App.MpvConnects++

	case KindAniListMatch:
		if a := e.AniList; a != nil {
			switch a.Method {
			case "manual":
				s.AniList.MatchManual++
			case "failed":
				s.AniList.MatchFailed++
			default:
				s.AniList.MatchAuto++
			}
			s.AniList.RateWaitSec += a.WaitSec
		}

	case KindAniListSync:
		if a := e.AniList; a != nil {
			if !a.OK {
				s.AniList.SyncFails++
				break
			}
			s.AniList.Syncs++
			if a.Method == "party" {
				s.AniList.PartySyncs++
			}
			s.both(y, func(t *Totals) { t.Syncs++ })
			if a.StatusBefore != a.StatusAfter && a.StatusAfter != "" {
				s.AniList.StatusChanges[orNone(a.StatusBefore)+">"+a.StatusAfter]++
				if a.StatusAfter == "COMPLETED" {
					s.AniList.Completions++
				}
			}
			if a.UserID > 0 {
				if _, ok := s.AniList.Users[a.UserID]; !ok {
					s.AniList.Users[a.UserID] = e.T
				}
			}
		}

	case KindAniListFix:
		s.AniList.Fixes++
	case KindAniListLogin:
		s.AniList.Logins++
		if a := e.AniList; a != nil && a.UserID > 0 {
			if _, ok := s.AniList.Users[a.UserID]; !ok {
				s.AniList.Users[a.UserID] = e.T
			}
		}
	case KindAniListLogout:
		s.AniList.Logouts++
	case KindAniListLimit:
		s.AniList.RateLimits++

	case KindPartyStart:
		if p := e.Party; p != nil {
			if p.Role == "host" {
				s.Party.Hosted++
			} else {
				s.Party.Joined++
			}
		}
	case KindPartyFail:
		s.Party.Failed++
	case KindPartyEnd:
		if p := e.Party; p != nil {
			s.Party.TotalSec += p.Sec
			s.Party.Reconnects += p.Reconnects
			if p.PeakViewers > s.Party.PeakViewers {
				s.Party.PeakViewers = p.PeakViewers
			}
			if p.Sec > s.Party.Longest.Sec {
				s.Party.Longest = Ref{T: p.Start, Sec: p.Sec, Count: p.PeakViewers}
			}
			for _, c := range p.People {
				if c.ID <= 0 {
					continue
				}
				ps, py := s.person(c, e.T, y)
				ps.Parties++
				py.Parties++
				ps.RoomSec += c.Sec
				py.RoomSec += c.Sec
				if c.Host && p.Role == "viewer" {
					ps.Hosted++
				}
			}
		}

	case KindMangaChapter:
		if m := e.Manga; m != nil {
			mt := s.mangaTitle(m, e.T)
			mt.Reads++
			mt.Chapters[fmt.Sprintf("%g", m.Chapter)] = true
			s.both(y, func(t *Totals) { t.Chapters++ })
			s.day(date).Chapters++
		}
	case KindMangaSession:
		if m := e.Manga; m != nil {
			mt := s.mangaTitle(m, e.T)
			mt.Sessions++
			mt.ActiveSec += m.ActiveSec
			s.both(y, func(t *Totals) { t.MangaSessions++; t.MangaSec += m.ActiveSec })
			s.day(date).MangaSec += m.ActiveSec
			if m.ActiveSec > s.Manga.Longest.Sec {
				s.Manga.Longest = Ref{T: m.Start, Title: m.Title, Sec: m.ActiveSec, Count: m.Chapters}
			}
		}

	case KindSetting:
		if st := e.Setting; st != nil {
			s.Settings[st.Key]++
		}
	case KindFeature:
		if e.Feature != "" {
			s.Features[e.Feature]++
		}
	case KindFillerWarning:
		s.Filler.Warnings++
	case KindUpdateCheck:
		if u := e.Update; u != nil {
			s.Updates.Checks++
			if u.Manual {
				s.Updates.ManualChecks++
			}
			switch u.Result {
			case "available":
				s.Updates.Available++
			case "failed":
				s.Updates.Failed++
			case "declined":
				s.Updates.Declined++
			}
		}
	case KindUpdateInstall:
		s.Updates.Installed++
	}
}

func orNone(s string) string {
	if s == "" {
		return "NONE"
	}
	return s
}

func (s *Summary) mangaTitle(m *MangaInfo, t int64) *MangaTitle {
	key := fmt.Sprintf("s%d", m.MangaID)
	mt := s.Manga.Titles[key]
	if mt == nil {
		mt = &MangaTitle{First: t, Chapters: map[string]bool{}}
		s.Manga.Titles[key] = mt
	}
	if m.Title != "" {
		mt.Title = m.Title
	}
	if m.AniID > 0 {
		mt.AniID = m.AniID
	}
	mt.Last = t
	return mt
}

func (s *Summary) applyWatch(w *WatchSession, loc *time.Location) {
	end := time.UnixMilli(w.End).In(loc)
	y, date := end.Year(), end.Format("2006-01-02")

	// Playing time by local hour/day/year, from the session's hour buckets.
	if len(w.Hours) > 0 {
		for _, h := range w.Hours {
			t := time.Unix(h[0], 0).In(loc)
			sec := float64(h[1])
			s.Hours[t.Hour()] += sec
			s.Weekdays[t.Weekday()] += sec
			s.day(t.Format("2006-01-02")).PlaySec += sec
			s.year(t.Year()).PlaySec += sec
			s.All.PlaySec += sec
			if w.Party != "" {
				s.day(t.Format("2006-01-02")).PartySec += sec
			}
		}
	} else {
		s.Hours[end.Hour()] += w.PlaySec
		s.Weekdays[end.Weekday()] += w.PlaySec
		s.day(date).PlaySec += w.PlaySec
		s.year(y).PlaySec += w.PlaySec
		s.All.PlaySec += w.PlaySec
	}

	glimpse := w.PlaySec < GlimpseSec
	for _, c := range w.With {
		if c.ID <= 0 || c.Sec <= 0 {
			continue
		}
		ps, py := s.person(c, w.End, y)
		ps.PlaySec += c.Sec
		py.PlaySec += c.Sec
		if !glimpse {
			ps.Sessions++
			py.Sessions++
			if w.Completed {
				ps.Completed++
				py.Completed++
			}
		}
	}

	if glimpse {
		s.both(y, func(t *Totals) { t.Glimpses++ })
		return
	}

	key := AnimeKey(w.AniID, firstNonEmpty(w.Title, w.ParsedTitle))
	epKey := key + ":" + w.Episode
	ep := s.Episodes[epKey]
	firstCompletion := w.Completed && (ep == nil || ep.Completed == 0)
	rewatch := w.Completed && !firstCompletion
	speedUp := w.ContentSec > w.PlaySec*speedUpRatio

	s.both(y, func(t *Totals) {
		t.ContentSec += w.ContentSec
		t.PausedSec += w.PausedSec
		t.Sessions++
		t.Restarts += w.Restarts
		t.Pauses += w.Pauses
		t.Seeks += w.SeeksFwd + w.SeeksBack
		t.SkippedSec += w.SeekFwdSec
		if w.Completed {
			t.Completed++
		} else {
			t.Partial++
		}
		if rewatch {
			t.Rewatched++
			t.RewatchSec += w.PlaySec
		}
		if w.Completed && w.Rewatch {
			t.ListRewatched++
		}
		if speedUp {
			t.SpeedUp++
		}
		if w.Party != "" {
			t.PartySessions++
			t.PartySec += w.PlaySec
		}
	})

	d := s.day(date)
	d.Sessions++
	if w.Completed {
		d.Completed++
	}
	if key != "" && !contains(d.Anime, key) {
		d.Anime = append(d.Anime, key)
	}
	s.Sources[firstNonEmpty(w.Source, "local")]++
	if w.Completed && w.Group != "" {
		s.Groups[w.Group]++
	}
	if w.Filler != nil && *w.Filler {
		s.Filler.FillerSec += w.PlaySec
		if w.Completed {
			s.Filler.FillerWatched++
		}
	}

	if key != "" {
		a := s.Anime[key]
		if a == nil {
			a = &AnimeStats{AniID: w.AniID, First: w.Start, Visits: 1}
			s.Anime[key] = a
		} else if time.Duration(w.Start-a.Last)*time.Millisecond >= RevisitGap {
			a.Visits++
		}
		a.Title = firstNonEmpty(w.Title, w.ParsedTitle, a.Title)
		if w.TotalEps > 0 {
			a.TotalEps = w.TotalEps
		}
		a.PlaySec += w.PlaySec
		a.ContentSec += w.ContentSec
		a.Sessions++
		if w.Completed {
			a.Completed++
		}
		if rewatch {
			a.Rewatched++
		}
		if firstCompletion {
			a.UniqueEps++
		}
		if w.End > a.Last {
			a.Last = w.End
		}

		ya := s.YearAnime[y]
		if ya == nil {
			ya = map[string]*AnimeYear{}
			s.YearAnime[y] = ya
		}
		ay := ya[key]
		if ay == nil {
			ay = &AnimeYear{}
			ya[key] = ay
		}
		ay.PlaySec += w.PlaySec
		ay.Sessions++
		if w.Completed {
			ay.Completed++
		}
		if firstCompletion {
			ay.UniqueEps++
		}
		if rewatch {
			ay.Rewatched++
		}

		if ep == nil {
			ep = &EpisodeStats{Anime: key, Episode: w.Episode, First: w.Start}
			s.Episodes[epKey] = ep
		}
		ep.Sessions++
		ep.PlaySec += w.PlaySec
		if w.Completed {
			ep.Completed++
		}
		ep.Last = w.End
	}

	// Records.
	ref := Ref{T: w.Start, ID: w.ID, Title: firstNonEmpty(w.Title, w.ParsedTitle), Episode: w.Episode, Sec: w.PlaySec}
	if s.Records.FirstWatch.T == 0 {
		s.Records.FirstWatch = ref
	}
	s.Records.LastWatch = ref
	if w.PlaySec > s.Records.LongestSession.Sec {
		s.Records.LongestSession = ref
	}
	if w.Completed && (s.Records.ShortestViewing.Sec == 0 || w.PlaySec < s.Records.ShortestViewing.Sec) {
		s.Records.ShortestViewing = ref
	}
	if w.SpeedMax > s.Records.FastestSpeed.Sec {
		r := ref
		r.Sec = w.SpeedMax
		s.Records.FastestSpeed = r
	}
	if d.Completed > s.Records.MostEpisodesDay.Count {
		s.Records.MostEpisodesDay = Ref{Date: date, Count: d.Completed}
	}
	if d.PlaySec > s.Records.MostTimeDay.Sec {
		s.Records.MostTimeDay = Ref{Date: date, Sec: d.PlaySec}
	}
	if len(d.Anime) > s.Records.MostAnimeDay.Count {
		s.Records.MostAnimeDay = Ref{Date: date, Count: len(d.Anime)}
	}

	// Sittings and marathons.
	st := &s.Sitting
	if st.Start == 0 || time.Duration(w.Start-st.LastEnd)*time.Millisecond > SittingGap {
		*st = Sitting{Start: w.Start}
		s.both(y, func(t *Totals) { t.Sittings++ })
	}
	st.LastEnd = w.End
	st.Sec += w.PlaySec
	if w.Completed {
		st.Completed++
	}
	if st.Completed >= MarathonEps && !st.Marathon {
		st.Marathon = true
		s.both(y, func(t *Totals) { t.Marathons++ })
	}
	if st.Sec > s.Records.LongestSitting.Sec {
		s.Records.LongestSitting = Ref{T: st.Start, Sec: st.Sec, Count: st.Completed}
	}
	if st.Completed > s.Records.MostEpisodesSitting.Count {
		s.Records.MostEpisodesSitting = Ref{T: st.Start, Sec: st.Sec, Count: st.Completed}
	}
}

// ---------------------------------------------------------------------------
// Derived statistics (computed on demand from the aggregates).
// ---------------------------------------------------------------------------

// Streak returns the current and longest run of consecutive days where
// counts(day) is true, as of the local date today ("2006-01-02"). A streak
// still counts as current if it ended yesterday.
func (s *Summary) Streak(today string, counts func(*Day) bool) (current, longest int) {
	var dates []string
	for d, v := range s.Days {
		if counts(v) {
			dates = append(dates, d)
		}
	}
	sort.Strings(dates)
	run := 0
	var prev time.Time
	for _, ds := range dates {
		t, err := time.Parse("2006-01-02", ds)
		if err != nil {
			continue
		}
		if !prev.IsZero() && t.Sub(prev) == 24*time.Hour {
			run++
		} else {
			run = 1
		}
		prev = t
		if run > longest {
			longest = run
		}
	}
	if len(dates) > 0 {
		last, _ := time.Parse("2006-01-02", dates[len(dates)-1])
		now, err := time.Parse("2006-01-02", today)
		if err == nil && (now.Equal(last) || now.Sub(last) == 24*time.Hour) {
			current = run
		}
	}
	return current, longest
}

// WatchStreak is the streak of days with at least StreakMinSec of anime.
func (s *Summary) WatchStreak(today string) (current, longest int) {
	return s.Streak(today, func(d *Day) bool { return d.PlaySec >= StreakMinSec })
}

// UsageStreak is the streak of days Koushin was running.
func (s *Summary) UsageStreak(today string) (current, longest int) {
	return s.Streak(today, func(d *Day) bool { return d.AppSec > 0 || d.Launches > 0 })
}

// PeakHour returns the local hour with the most playing time (-1 if none).
func (s *Summary) PeakHour() int { return argmax(s.Hours[:]) }

// PeakWeekday returns the weekday with the most playing time (-1 if none).
func (s *Summary) PeakWeekday() time.Weekday { return time.Weekday(argmax(s.Weekdays[:])) }

// PeakMonth returns the "2006-01" month with the most playing time.
func (s *Summary) PeakMonth(year int) (month string, sec float64) {
	byMonth := map[string]float64{}
	for d, v := range s.Days {
		if year == 0 || strings.HasPrefix(d, fmt.Sprintf("%04d-", year)) {
			byMonth[d[:7]] += v.PlaySec
		}
	}
	for m, v := range byMonth {
		if v > sec || (v == sec && m < month) {
			month, sec = m, v
		}
	}
	return month, sec
}

// TopAnime returns anime keys sorted by playing time for a year (0 = all time).
func (s *Summary) TopAnime(year, n int) []string {
	type kv struct {
		k string
		v float64
	}
	var list []kv
	if year == 0 {
		for k, a := range s.Anime {
			list = append(list, kv{k, a.PlaySec})
		}
	} else {
		for k, a := range s.YearAnime[year] {
			list = append(list, kv{k, a.PlaySec})
		}
	}
	sort.Slice(list, func(i, j int) bool {
		if list[i].v != list[j].v {
			return list[i].v > list[j].v
		}
		return list[i].k < list[j].k
	})
	out := make([]string, 0, n)
	for i := 0; i < len(list) && (n <= 0 || i < n); i++ {
		out = append(out, list[i].k)
	}
	return out
}

func argmax(v []float64) int {
	best, idx := 0.0, -1
	for i, x := range v {
		if x > best {
			best, idx = x, i
		}
	}
	return idx
}

func contains(list []string, s string) bool {
	for _, x := range list {
		if x == s {
			return true
		}
	}
	return false
}

func firstNonEmpty(v ...string) string {
	for _, s := range v {
		if strings.TrimSpace(s) != "" {
			return s
		}
	}
	return ""
}
