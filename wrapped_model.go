package main

// wrapped_model.go is the data model of Koushin Wrapped: one JSON document
// per year, built by Go and frozen. The page for a year only reads this
// document (it never calls AniList or AnimeThemes itself).
//
// The model holds facts, not pages. A section is present only when there is
// enough data for it (the thresholds live in Go, see wrapped_build.go), so
// the page simply skips what's missing. Missing means "no data"; a 0 is a
// real zero.
//
// Every headline number says where it comes from ("koushin", "anilist" or
// "animethemes") and whether it's an estimate. Adding fields is fine; a
// rename or removal bumps wrappedSchema.

const wrappedSchema = 1

// Sources of numbers.
const (
	srcKoushin     = "koushin"
	srcAniList     = "anilist"
	srcAnimeThemes = "animethemes"
)

type wrappedDoc struct {
	Schema      int    `json:"schema"`
	Year        int    `json:"year"`
	GeneratedAt string `json:"generatedAt"` // RFC 3339, local time
	Window      struct {
		From   string `json:"from"`   // local date, inclusive
		Cutoff string `json:"cutoff"` // local date, exclusive
	} `json:"window"`
	Sources wSources `json:"sources"`

	User *wUser `json:"user,omitempty"` // AniList; never on share cards unless the user ticks it
	// The user's AniList score format: POINT_100, POINT_10_DECIMAL, POINT_10, POINT_5 or POINT_3.
	ScoreFormat string             `json:"scoreFormat,omitempty"`
	Media       map[string]*wMedia `json:"media"` // every show/manga referenced, by key ("a<id>", "m<id>", "t<title>")

	Numbers     *wNumbers     `json:"numbers,omitempty"`
	Rank        *wRank        `json:"rank,omitempty"`  // compared with other AniList users
	Top         *wTop         `json:"top,omitempty"`   // most watched (hours)
	Rated       *wRated       `json:"rated,omitempty"` // top 5 by your AniList scores
	Months      *wMonths      `json:"months,omitempty"`
	Genres      *wGenres      `json:"genres,omitempty"`   // most watched genres (hours)
	FavGenre    *wFavGenre    `json:"favGenre,omitempty"` // the genre you scored highest
	People      *wPeople      `json:"people,omitempty"`
	Seasons     *wSeasons     `json:"seasons,omitempty"`
	Taste       *wTaste       `json:"taste,omitempty"`
	Finished    *wFinished    `json:"finished,omitempty"`
	Manga       *wManga       `json:"manga,omitempty"`
	Calendar    *wCalendar    `json:"calendar,omitempty"`  // every day of the year
	Fast        *wFast        `json:"fast,omitempty"`      // finished the quickest
	Gems        *wGems        `json:"gems,omitempty"`      // least and most popular shows
	Stayed      *wStayed      `json:"stayed,omitempty"`    // finished what others drop
	Decades     *wDecades     `json:"decades,omitempty"`   // oldest show, shows per decade
	Crew        *wCrew        `json:"crew,omitempty"`      // director and composer
	Tags        *wTags        `json:"tags,omitempty"`      // AniList tags (no spoilers)
	Backlog     *wBacklog     `json:"backlog,omitempty"`   // added to Planning vs started from it
	Simulcast   *wSimulcast   `json:"simulcast,omitempty"` // how soon after airing
	Movies      *wMovies      `json:"movies,omitempty"`
	Covers      []string      `json:"covers,omitempty"` // media keys of the year's shows, most watched first
	Koushin     *wKoushin     `json:"koushin,omitempty"`
	Personality *wPersonality `json:"personality,omitempty"`
	Games       wGames        `json:"games"`
}

type wSources struct {
	Koushin struct {
		Available     bool   `json:"available"`               // any statistics in the window
		TrackingSince string `json:"trackingSince,omitempty"` // local date of the first statistics event (this year)
	} `json:"koushin"`
	AniList struct {
		SignedIn         bool `json:"signedIn"`
		ActivityDisabled bool `json:"activityDisabled,omitempty"` // list activity off: month-by-month etc. can't be built
	} `json:"anilist"`
}

// wNum is one headline number.
type wNum struct {
	Value    float64 `json:"value"`
	Source   string  `json:"source"`
	Estimate bool    `json:"estimate,omitempty"`
	AtLeast  bool    `json:"atLeast,omitempty"` // some of it couldn't be counted: the real number is higher
}

type wUser struct {
	Name   string `json:"name"`
	Avatar string `json:"avatar,omitempty"` // image key
}

type wMedia struct {
	Title      string `json:"title"`
	Cover      string `json:"cover,omitempty"` // image key; missing = draw a typographic cover
	Color      string `json:"color,omitempty"` // AniList's cover colour
	Format     string `json:"format,omitempty"`
	Episodes   int    `json:"episodes,omitempty"`
	Season     string `json:"season,omitempty"`
	SeasonYear int    `json:"seasonYear,omitempty"`
	Adult      bool   `json:"adult,omitempty"`   // never on share cards
	Private    bool   `json:"private,omitempty"` // a private list entry: never on share cards
}

type wNumbers struct {
	Anime    *wNum `json:"anime,omitempty"`    // shows watched in the year
	Episodes *wNum `json:"episodes,omitempty"` // episodes watched in the year
	Hours    *wNum `json:"hours,omitempty"`    // hours (estimate: episodes × episode length)
	Manga    *wNum `json:"manga,omitempty"`
	Chapters *wNum `json:"chapters,omitempty"`
}

// wRank is how the year compares with other AniList users: Top 5 means more
// than about 95% of them. Rough on purpose (see wrapped_rank.go); 0 = not in
// the top half, or no data.
type wRank struct {
	Source   string `json:"source"`
	Estimate bool   `json:"estimate"`
	Hours    int    `json:"hours,omitempty"`
	Shows    int    `json:"shows,omitempty"`
	Chapters int    `json:"chapters,omitempty"`
}

type wTop struct {
	Source   string     `json:"source"`
	Estimate bool       `json:"estimate,omitempty"` // hours are estimates
	Items    []wTopItem `json:"items"`              // most watched first, 3-5
}

type wTopItem struct {
	Media    string  `json:"media"`
	Episodes int     `json:"episodes"`
	Hours    float64 `json:"hours"`
	Score    int     `json:"score,omitempty"` // the user's score, 0-100
	Rewatch  bool    `json:"rewatch,omitempty"`
}

// wRated is a top list by the user's own scores. Equal scores are ordered by
// what was finished this year first, then by time spent, so the list is
// stable; Tied marks an item with the same score as the one before it.
type wRated struct {
	Source     string       `json:"source"`
	Scored     int          `json:"scored"`               // titles scored this year
	Items      []wRatedItem `json:"items"`                // best first, up to 5
	MoreAtLast int          `json:"moreAtLast,omitempty"` // more titles with the last item's score
}

type wRatedItem struct {
	Media    string  `json:"media"`
	Score    int     `json:"score"` // 0-100
	Shown    string  `json:"shown"` // the score as the user gave it (8.5, 4★, …)
	Average  int     `json:"average,omitempty"`
	Hours    float64 `json:"hours,omitempty"`
	Episodes int     `json:"episodes,omitempty"` // chapters for manga
	Tied     bool    `json:"tied,omitempty"`
}

type wFavGenre struct {
	Source string   `json:"source"`
	Name   string   `json:"name"`
	Score  float64  `json:"score"` // your average score for it, 0-100
	Count  int      `json:"count"` // scored shows of that genre
	Media  []string `json:"media"` // up to 3, best scored first
}

type wMonths struct {
	Source string  `json:"source"`
	Unit   string  `json:"unit"`   // "episodes"
	Values [12]int `json:"values"` // January first
	Best   int     `json:"best"`   // index of the biggest month
}

type wGenres struct {
	Source string   `json:"source"`
	Items  []wGenre `json:"items"` // top genres, biggest share first
}

type wGenre struct {
	Name    string  `json:"name"`
	Share   float64 `json:"share"`             // share of the year's hours (shows have several genres)
	AllTime float64 `json:"allTime,omitempty"` // share of all-time hours, if AniList has it
}

type wPeople struct {
	Source     string  `json:"source"`
	Studio     *wNamed `json:"studio,omitempty"`
	VoiceActor *wVA    `json:"voiceActor,omitempty"`
}

type wNamed struct {
	Name  string   `json:"name"`
	Count int      `json:"count"` // shows
	Media []string `json:"media"` // up to 3
}

type wVA struct {
	Name       string       `json:"name"`
	Image      string       `json:"image,omitempty"`
	Shows      int          `json:"shows"`
	Characters []wCharacter `json:"characters"` // up to 3
}

type wCharacter struct {
	Name  string `json:"name"`
	Image string `json:"image,omitempty"`
	Media string `json:"media"`
}

type wSeasons struct {
	Source   string   `json:"source"`
	Seasonal int      `json:"seasonal"` // shows that aired in the year
	Older    int      `json:"older"`    // shows from earlier years
	Season   string   `json:"season,omitempty"`
	Count    int      `json:"count,omitempty"` // shows from that season
	Media    []string `json:"media,omitempty"` // up to 3 from that season
}

type wTaste struct {
	Source    string     `json:"source"`
	Scored    int        `json:"scored"`
	MeanDelta float64    `json:"meanDelta"` // your score - AniList average, on average (0-100 scale)
	HotTakes  []wHotTake `json:"hotTakes,omitempty"`
}

type wHotTake struct {
	Media   string `json:"media"`
	Score   int    `json:"score"`
	Shown   string `json:"shown"`
	Average int    `json:"average"`
}

type wFinished struct {
	Source     string   `json:"source"`
	Completed  wNum     `json:"completed"`
	Dropped    wNum     `json:"dropped"`
	QuickDrops int      `json:"quickDrops"` // dropped within 3 episodes
	Media      []string `json:"media,omitempty"`
}

type wManga struct {
	Source     string       `json:"source"`
	Chapters   int          `json:"chapters"`
	Titles     int          `json:"titles"`
	Top        []wMangaItem `json:"top"` // most chapters first, up to 5
	Started    int          `json:"started"`
	Completed  int          `json:"completed"`
	Months     []int        `json:"months,omitempty"` // chapters per month, January first
	BestMonth  int          `json:"bestMonth,omitempty"`
	Genre      string       `json:"genre,omitempty"` // most read, by chapters
	GenreShare float64      `json:"genreShare,omitempty"`
	Rated      *wRated      `json:"rated,omitempty"`
}

type wMangaItem struct {
	Media    string `json:"media"`
	Chapters int    `json:"chapters"`
}

type wKoushin struct {
	Source         string      `json:"source"`
	Since          string      `json:"since"` // local date Koushin started counting (this year)
	Hours          float64     `json:"hours"`
	Episodes       int         `json:"episodes"`
	Shows          int         `json:"shows"`
	Days           int         `json:"days"` // days with anime
	LateShare      float64     `json:"lateShare"`
	PeakHour       int         `json:"peakHour"`
	Clock          [24]float64 `json:"clock"` // share of playing time per local hour
	LongestSitting *wSitting   `json:"longestSitting,omitempty"`
	Top            []wTopItem  `json:"top,omitempty"`
	Theme          *wTheme     `json:"theme,omitempty"`

	// Each of these is a page of its own; missing = not enough data for it.
	DetailSince string     `json:"detailSince,omitempty"` // local date the 0.3.5 details start (seeks, openings, audio)
	When        *wWhen     `json:"when,omitempty"`
	Binges      *wBinges   `json:"binges,omitempty"`
	Speed       *wSpeed    `json:"speed,omitempty"`
	Skips       *wSkips    `json:"skips,omitempty"`
	Rewound     *wMoment   `json:"rewound,omitempty"` // the scene gone back to most
	Openings    *wOpenings `json:"openings,omitempty"`
	Party       *wParty    `json:"party,omitempty"`
	Setup       *wSetup    `json:"setup,omitempty"`     // audio and video quality
	Rewatched   *wMoment   `json:"rewatched,omitempty"` // the episode finished most often
	Filler      *wFiller   `json:"filler,omitempty"`
	App         *wApp      `json:"app,omitempty"`
}

// wMoment is one episode something happened in.
type wMoment struct {
	Media    string  `json:"media"`
	Episode  string  `json:"episode,omitempty"`
	Date     string  `json:"date,omitempty"`     // local date
	Time     string  `json:"time,omitempty"`     // local time, "03:12"
	Position int     `json:"position,omitempty"` // seconds into the episode
	Count    int     `json:"count,omitempty"`
	Speed    float64 `json:"speed,omitempty"`
}

type wWhen struct {
	Weekday      int      `json:"weekday"` // Sunday = 0
	WeekdayShare float64  `json:"weekdayShare"`
	Latest       *wMoment `json:"latest,omitempty"`
}

type wBinges struct {
	Marathons  int    `json:"marathons"`     // sittings with 3+ finished episodes
	Most       int    `json:"most"`          // most episodes finished in one sitting
	Day        string `json:"day,omitempty"` // the day with the most finished episodes
	DayEps     int    `json:"dayEpisodes"`   //
	Streak     int    `json:"streak"`        // most days in a row with anime
	StreakFrom string `json:"streakFrom,omitempty"`
}

type wSpeed struct {
	Episodes int      `json:"episodes"` // watched faster than 1x
	SavedMin int      `json:"savedMinutes"`
	Fastest  *wMoment `json:"fastest,omitempty"` // Speed = the average over that viewing
}

type wSkips struct {
	Pauses     int `json:"pauses"`
	PausedMin  int `json:"pausedMinutes"`
	SkippedMin int `json:"skippedMinutes"`
	RewoundMin int `json:"rewoundMinutes"`
	Rewinds    int `json:"rewinds"`
}

type wOpenings struct {
	Watched int     `json:"watched"`
	Skipped int     `json:"skipped"`
	Total   int     `json:"total"`           // openings in the episodes, including ones Koushin couldn't tell
	Never   *wTheme `json:"never,omitempty"` // heard 3+ times, never skipped
}

type wParty struct {
	Parties int      `json:"parties"`
	Hours   float64  `json:"hours"`
	Hosted  int      `json:"hosted"`
	Peak    int      `json:"peak,omitempty"`
	With    string   `json:"with,omitempty"` // the person watched with most (never on share cards)
	WithHrs float64  `json:"withHours,omitempty"`
	WithEps int      `json:"withEpisodes,omitempty"`
	People  int      `json:"people,omitempty"`
	Media   []string `json:"media,omitempty"`
}

type wSetup struct {
	Japanese   float64 `json:"japanese"` // share of the time with a known audio language
	HasAudio   bool    `json:"hasAudio"`
	Resolution string  `json:"resolution,omitempty"`
	ResEps     int     `json:"resolutionEpisodes,omitempty"`
}

type wFiller struct {
	Episodes int    `json:"episodes"`
	Media    string `json:"media,omitempty"` // the show with the most
	ShowEps  int    `json:"showEpisodes,omitempty"`
}

type wApp struct {
	Hours    float64 `json:"hours"` // Koushin running
	Launches int     `json:"launches"`
	Syncs    int     `json:"syncs"` // AniList updates made
	Crashes  int     `json:"crashes"`
	Updates  int     `json:"updates"`
}

type wSitting struct {
	Minutes  int    `json:"minutes"`
	Episodes int    `json:"episodes"`
	Date     string `json:"date"`
}

type wTheme struct {
	Source   string `json:"source"` // "animethemes+koushin"
	Type     string `json:"type"`   // OP / ED
	Slug     string `json:"slug"`
	Song     string `json:"song"`
	Artist   string `json:"artist,omitempty"`
	Image    string `json:"image,omitempty"` // artist photo from AniList, if matched
	Media    string `json:"media"`
	Episodes int    `json:"episodes"`
}

type wPersonality struct {
	Main wLabel   `json:"main"`
	Also []wLabel `json:"also,omitempty"`
}

type wLabel struct {
	ID   string `json:"id"`
	Name string `json:"name"`
	Line string `json:"line"` // why: "61% of what you logged was after 22:00"
}

type wGames struct {
	GuessHours    *wGuessHours `json:"guessHours,omitempty"`
	GuessTop      *wGuessTop   `json:"guessTop,omitempty"`      // which did you watch most?
	GuessRated    *wGuessTop   `json:"guessRated,omitempty"`    // which did you score highest?
	GuessChapters *wGuessHours `json:"guessChapters,omitempty"` // how many chapters?
	GuessOpening  *wGuessOP    `json:"guessOpening,omitempty"`  // which anime is this opening from?
	SameVoice     *wSameVoice  `json:"sameVoice,omitempty"`     // who else has this character's voice?
	WatchOrder    []wOrderItem `json:"watchOrder,omitempty"`    // put these in the order you started them
}

type wOrderItem struct {
	Media string `json:"media"`
	Date  string `json:"date"` // local date the user started it (list start date, else first episode logged)
}

type wGuessHours struct {
	Answer   int    `json:"answer"`
	Max      int    `json:"max"`
	Source   string `json:"source"`
	Estimate bool   `json:"estimate,omitempty"`
}

type wGuessTop struct {
	Options []string `json:"options"` // media keys, already shuffled
	Answer  string   `json:"answer"`
}

// wGuessOP plays an opening (or shows its title when there's no audio) and
// asks which show it's from.
type wGuessOP struct {
	Options []string `json:"options"` // media keys, already shuffled
	Answer  string   `json:"answer"`
	Slug    string   `json:"slug"`
	Song    string   `json:"song"`
	Artist  string   `json:"artist,omitempty"`
	OfYear  bool     `json:"ofYear,omitempty"` // it's also the opening heard most
}

// wSameVoice shows a character and asks which other one has the same voice.
type wSameVoice struct {
	Most    bool         `json:"most,omitempty"` // the voice heard in the most shows this year
	Actor   string       `json:"actor"`
	Image   string       `json:"image,omitempty"`
	Clue    wCharacter   `json:"clue"`
	Options []wCharacter `json:"options"`
	Answer  int          `json:"answer"` // index in Options
}

// wCalendar is one value per day from 1 January.
type wCalendar struct {
	Source     string `json:"source"`
	Unit       string `json:"unit"` // "episodes" (AniList) or "minutes" (Koushin)
	Days       []int  `json:"days"`
	Active     int    `json:"active"` // days with anime
	Best       int    `json:"best"`   // index of the biggest day
	Streak     int    `json:"streak"` // most active days in a row
	StreakFrom int    `json:"streakFrom"`
}

type wFast struct {
	Source string      `json:"source"`
	Items  []wFastItem `json:"items"` // most episodes a day first, up to 4
}

type wFastItem struct {
	Media    string `json:"media"`
	Episodes int    `json:"episodes"`
	Days     int    `json:"days"` // first to last day, both counted
}

type wGems struct {
	Source  string   `json:"source"`
	Rare    wPopular `json:"rare"`
	Popular wPopular `json:"popular"`
	Under   int      `json:"under"` // shows on fewer than 10,000 lists
	Shows   int      `json:"shows"`
}

type wPopular struct {
	Media string `json:"media"`
	Lists int    `json:"lists"` // people with it on their AniList
}

type wStayed struct {
	Source string        `json:"source"`
	Items  []wStayedItem `json:"items"` // most dropped first, up to 4
}

type wStayedItem struct {
	Media   string  `json:"media"`
	Dropped float64 `json:"dropped"` // share of the people who started it
}

type wDecades struct {
	Source string    `json:"source"`
	Oldest string    `json:"oldest"` // media key
	Year   int       `json:"year"`
	Items  []wDecade `json:"items"` // oldest first, without empty ends
}

type wDecade struct {
	Decade int `json:"decade"` // 1990
	Shows  int `json:"shows"`
}

type wCrew struct {
	Source   string   `json:"source"`
	Director *wCredit `json:"director,omitempty"`
	Composer *wCredit `json:"composer,omitempty"`
}

type wCredit struct {
	Name  string   `json:"name"`
	Image string   `json:"image,omitempty"`
	Shows int      `json:"shows"`
	Media []string `json:"media"` // up to 3
}

type wTags struct {
	Source string `json:"source"`
	Of     int    `json:"of"` // shows with tags
	Items  []wTag `json:"items"`
}

type wTag struct {
	Name  string `json:"name"`
	Shows int    `json:"shows"`
}

type wBacklog struct {
	Source  string `json:"source"`
	Added   int    `json:"added"`             // put on Planning this year
	Started int    `json:"started"`           // started this year after waiting on the list
	Waiting int    `json:"waiting"`           // still on Planning
	Longest string `json:"longest,omitempty"` // the started show that waited longest
	Days    int    `json:"days,omitempty"`
}

type wSimulcast struct {
	Source   string   `json:"source"`
	Episodes int      `json:"episodes"` // logged within a week of airing
	Shows    int      `json:"shows"`
	Hours    float64  `json:"hours"` // the median wait
	Fastest  *wMoment `json:"fastest,omitempty"`
	Minutes  int      `json:"minutes,omitempty"` // ...its wait
}

type wMovies struct {
	Source string   `json:"source"`
	Count  int      `json:"count"`
	Hours  float64  `json:"hours"`
	Media  []string `json:"media"` // best scored first, up to 4
}
