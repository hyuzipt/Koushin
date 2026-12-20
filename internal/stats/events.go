package stats

import "time"

// EventVersion is the schema version written into every event. Bump it when
// the meaning of an existing field changes, and handle older versions in
// Summary.Apply. Adding new optional fields doesn't need a bump.
const EventVersion = 1

// Event kinds. Every statistic is derived from these events, so historical
// data can be re-aggregated with new rules in future versions.
const (
	KindAppStart      = "app.start"      // App
	KindAppStop       = "app.stop"       // App
	KindAppUnclean    = "app.unclean"    // App: previous run ended without a clean shutdown
	KindSleep         = "app.sleep"      // App: the computer slept/hibernated while Koushin ran
	KindMpvConnect    = "mpv.connect"    //
	KindMpvDisconnect = "mpv.disconnect" // App.Sec = connected time
	KindWatch         = "watch"          // Watch: one finished playback session
	KindAniListMatch  = "anilist.match"  // AniList
	KindAniListSync   = "anilist.sync"   // AniList
	KindAniListFix    = "anilist.fix"    // AniList: manual "Select correct anime"
	KindAniListLogin  = "anilist.login"  // AniList
	KindAniListLogout = "anilist.logout" // AniList
	KindAniListLimit  = "anilist.limit"  // AniList: rate limit started
	KindPartyStart    = "party.start"    // Party
	KindPartyEnd      = "party.end"      // Party
	KindPartyFail     = "party.fail"     // Party
	KindMangaChapter  = "manga.chapter"  // Manga
	KindMangaSession  = "manga.session"  // Manga
	KindSetting       = "setting"        // Setting
	KindFillerWarning = "filler.warning" // AniList (ID + episode)
	KindUpdateCheck   = "update.check"   // Update
	KindUpdateInstall = "update.install" // Update
	KindFeature       = "feature"        // Feature: a UI feature was opened
)

// Event is one entry in the statistics journal.
type Event struct {
	V    int    `json:"v"`
	Seq  uint64 `json:"s"`           // assigned by the store, strictly increasing
	T    int64  `json:"t"`           // unix milliseconds (UTC)
	TZ   int    `json:"z,omitempty"` // local UTC offset in minutes at the time
	Kind string `json:"k"`

	App     *AppInfo      `json:"app,omitempty"`
	Watch   *WatchSession `json:"w,omitempty"`
	AniList *AniListInfo  `json:"al,omitempty"`
	Party   *PartyInfo    `json:"p,omitempty"`
	Manga   *MangaInfo    `json:"m,omitempty"`
	Setting *SettingInfo  `json:"set,omitempty"`
	Update  *UpdateInfo   `json:"up,omitempty"`
	Feature string        `json:"f,omitempty"`
}

// Time returns the event time in the time zone it was recorded in.
func (e *Event) Time() time.Time {
	return time.UnixMilli(e.T).In(time.FixedZone("", e.TZ*60))
}

// AppInfo describes app lifecycle events.
type AppInfo struct {
	Version   string  `json:"ver,omitempty"`
	SessionID string  `json:"id,omitempty"`   // one ID per Koushin run
	Autostart bool    `json:"auto,omitempty"` // launched by "Run on Windows startup"
	FirstRun  bool    `json:"first,omitempty"`
	Start     int64   `json:"start,omitempty"` // unix ms, for stop/unclean
	Sec       float64 `json:"sec,omitempty"`   // awake uptime (stop/unclean), sleep length, or mpv connected time
	MpvSec    float64 `json:"mpv,omitempty"`   // part of Sec with mpv connected
	Reason    string  `json:"why,omitempty"`
	// Days splits Sec by local date ("2006-01-02"), for stop/unclean events.
	Days map[string]float64 `json:"days,omitempty"`
}

// WatchSession is one continuous playback of one episode/file. It is written
// when the session ends (or recovered after a crash).
//
// Times are measured from mpv itself:
//   - PlaySec: real time spent playing (not paused). Sleep and freezes are
//     excluded because mpv's position has to actually advance.
//   - ContentSec: media time consumed (PlaySec × speed, without seeks).
//   - PausedSec: real time spent paused.
type WatchSession struct {
	ID    string `json:"id"`
	Start int64  `json:"start"` // unix ms
	End   int64  `json:"end"`   // unix ms

	// What was watched.
	AniID       int    `json:"ani,omitempty"`
	Title       string `json:"title,omitempty"`   // AniList title, or parsed title if unresolved
	ParsedTitle string `json:"ptitle,omitempty"`  // title parsed from the file name
	Episode     string `json:"ep,omitempty"`      // as detected ("12", "12.5", "")
	EpTitle     string `json:"eptitle,omitempty"` // episode title, if the file name has one
	TotalEps    int    `json:"total,omitempty"`
	Season      int    `json:"season,omitempty"`
	Year        int    `json:"year,omitempty"`
	Group       string `json:"group,omitempty"` // release group
	Resolution  string `json:"res,omitempty"`
	FileName    string `json:"file,omitempty"` // base name only, never the folder
	Source      string `json:"src,omitempty"`  // "local", "stream", "party"
	Resolved    string `json:"how,omitempty"`  // AniList match: "auto", "manual", "failed"

	// Context.
	Party     string `json:"party,omitempty"`  // "host" or "viewer" if in a watch party
	Rewatch   bool   `json:"rw,omitempty"`     // AniList said Completed/Repeating when it started
	RPC       bool   `json:"rpc,omitempty"`    // Discord Rich Presence was on
	Synced    bool   `json:"sync,omitempty"`   // AniList progress was updated in this session
	Filler    *bool  `json:"filler,omitempty"` // known from animefillerlist.com, if looked up
	EndReason string `json:"why,omitempty"`    // file-change, idle, mpv-closed, app-exit, long-pause, party-left, recovered

	// Measurements.
	PlaySec     float64 `json:"play"`
	ContentSec  float64 `json:"content"`
	PausedSec   float64 `json:"paused,omitempty"`
	Pauses      int     `json:"pauses,omitempty"`
	SeeksFwd    int     `json:"skf,omitempty"`
	SeeksBack   int     `json:"skb,omitempty"`
	SeekFwdSec  float64 `json:"skfs,omitempty"`
	SeekBackSec float64 `json:"skbs,omitempty"`
	Restarts    int     `json:"restarts,omitempty"`
	SpeedMin    float64 `json:"spmin,omitempty"`
	SpeedMax    float64 `json:"spmax,omitempty"`
	Duration    float64 `json:"dur,omitempty"` // media length
	StartPos    float64 `json:"p0"`
	EndPos      float64 `json:"p1"`
	MaxPos      float64 `json:"pmax"`
	Coverage    float64 `json:"cov,omitempty"` // share of the media actually played (0..1), seeks excluded
	Completed   bool    `json:"done,omitempty"`
	ReachedEnd  bool    `json:"end95,omitempty"`

	// Playing time per UTC hour: [unix seconds of hour start, seconds played].
	Hours [][2]int64 `json:"hours,omitempty"`

	// With lists the other people in the watch party who shared their
	// AniList account, with the part of PlaySec they were in the room for.
	With []Companion `json:"with,omitempty"`

	// Where things happened inside the episode (0.3.5+). Raw measurements,
	// so the OP/ED classification (themes.go) can be re-run with new rules.

	// Played lists the merged ranges of the media that actually played
	// ([from, to] in seconds, sorted; up to 128), seeks excluded.
	Played [][2]float64 `json:"played,omitempty"`
	// Seeks lists position jumps in order: [from, to, at], positions in
	// seconds and at = seconds of real time since the session started. At
	// most MaxSeeks are kept; SeeksFwd/SeeksBack/Restarts count all of them.
	Seeks [][3]float64 `json:"seeks,omitempty"`
	// Chapters of the file, as mpv reports them (most releases have none).
	Chapters []Chapter `json:"chapters,omitempty"`
	// Themes are the openings/endings AnimeThemes lists for this episode,
	// from the lookup the tray already made (never fetched for statistics).
	Themes []ThemeRef `json:"themes,omitempty"`
	// Audio and subtitle track languages selected when the file started, as
	// the file tags them ("jpn", "eng"...; "" = untagged or no subtitles).
	AudioLang string `json:"alang,omitempty"`
	SubLang   string `json:"slang,omitempty"`
	HasSubs   bool   `json:"subs,omitempty"` // a subtitle track was selected
}

// Chapter is one chapter mark of a file.
type Chapter struct {
	T     float64 `json:"t"`               // start, seconds
	Title string  `json:"title,omitempty"` // as tagged in the file, shortened
}

// ThemeRef is an opening or ending from AnimeThemes.
type ThemeRef struct {
	ID     int    `json:"id"`             // AnimeThemes theme ID
	Type   string `json:"type"`           // "OP" or "ED"
	Slug   string `json:"slug,omitempty"` // "OP1", "ED2"...
	Song   string `json:"song,omitempty"`
	Artist string `json:"artist,omitempty"`
	// Exact: AnimeThemes' episode ranges say this theme belongs to the
	// episode. False when the ranges are missing and it only might.
	Exact bool `json:"exact,omitempty"`
}

// WallSec is the session's real duration from start to end.
func (w *WatchSession) WallSec() float64 { return float64(w.End-w.Start) / 1000 }

// AniListInfo describes AniList events. Only information Koushin already has
// is recorded; no extra API calls are made for statistics.
type AniListInfo struct {
	UserID   int    `json:"uid,omitempty"`
	AniID    int    `json:"ani,omitempty"`
	FromID   int    `json:"from,omitempty"` // manual correction: previous match
	Title    string `json:"title,omitempty"`
	Episode  int    `json:"ep,omitempty"`
	TotalEps int    `json:"total,omitempty"`
	Method   string `json:"how,omitempty"` // match: "auto", "manual", "failed"; sync: "auto", "party"
	// List entry before and after a sync (history AniList itself doesn't keep).
	StatusBefore   string  `json:"st0,omitempty"`
	ProgressBefore int     `json:"pr0,omitempty"`
	StatusAfter    string  `json:"st1,omitempty"`
	OK             bool    `json:"ok,omitempty"`
	Error          string  `json:"err,omitempty"`
	WaitSec        float64 `json:"wait,omitempty"` // time spent waiting on rate limits
}

// PartyInfo describes watch party events. Nothing about other people is
// recorded beyond the viewer count the host already sees.
type PartyInfo struct {
	Role        string  `json:"role"` // "host" or "viewer"
	Code        string  `json:"code,omitempty"`
	Start       int64   `json:"start,omitempty"`
	Sec         float64 `json:"sec,omitempty"`
	PeakViewers int     `json:"peak,omitempty"`
	Reconnects  int     `json:"reconn,omitempty"`
	Reason      string  `json:"why,omitempty"`

	// People: others who shared their AniList account, with how long they
	// were in the room at the same time as you (party.end only).
	People []Companion `json:"people,omitempty"`
}

// Companion is someone you were in a watch party with. Only people whose
// Koushin shares their AniList account are known; everyone else isn't
// recorded at all.
type Companion struct {
	ID   int     `json:"id"`             // AniList user ID
	Name string  `json:"name,omitempty"` // AniList name at the time
	Host bool    `json:"host,omitempty"` // they were the host
	Sec  float64 `json:"sec"`            // seconds together (see where it's used)
}

// MangaInfo describes Suwayomi reading events.
type MangaInfo struct {
	MangaID  int     `json:"id,omitempty"` // Suwayomi manga ID
	AniID    int     `json:"ani,omitempty"`
	Title    string  `json:"title,omitempty"`
	Chapter  float64 `json:"ch,omitempty"`
	Chapters int     `json:"chs,omitempty"` // session: chapters read
	Start    int64   `json:"start,omitempty"`
	// ActiveSec is the span between the first and last page turn of a reading
	// session. Suwayomi doesn't report exact reading time, so this is the
	// measurable window, not time spent looking at pages.
	ActiveSec float64 `json:"sec,omitempty"`
	Status    string  `json:"status,omitempty"` // manga publishing status, as Suwayomi reports it
}

// SettingInfo records a settings change from the tray menu.
type SettingInfo struct {
	Key   string `json:"key"`
	Value bool   `json:"on"`
}

// UpdateInfo records update checks and installs.
type UpdateInfo struct {
	Manual bool   `json:"manual,omitempty"`
	Result string `json:"result,omitempty"` // "current", "available", "failed", "declined", "installed"
	From   string `json:"from,omitempty"`
	To     string `json:"to,omitempty"`
}
