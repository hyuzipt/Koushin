package wrapped

// anilist.go fetches what Wrapped needs from AniList, once per year.
//
// AniList is currently limited to 30 requests/min, and Koushin's own limiter
// only reacts to a 429 (which then pauses live progress syncing too). So
// Wrapped paces itself: one request at a time, leaving about 20% of each
// minute's budget free for Koushin's normal syncing. A rate limit never fails
// it: it waits for as long as AniList asks, slows down and goes on where it
// was. A typical year is about 50 requests (≈ 2 min).

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"time"

	"koushin/internal/util"
)

// wrappedClient has a longer timeout than the shared client: a big list
// collection can take several seconds.
var wrappedClient = &http.Client{Timeout: 45 * time.Second}

// alPacer spaces out Wrapped's AniList requests.
type alPacer struct {
	ua    string
	limit int // X-RateLimit-Limit last seen
	slow  int // times AniList said "too many requests": the pace drops (up to 3)
	last  time.Time
	sleep func(context.Context, time.Duration) error
	url   string // AniList GraphQL endpoint (tests point it elsewhere)
	count int    // requests sent
}

func newALPacer(ua string) *alPacer {
	return &alPacer{ua: ua, limit: 30, sleep: sleepErr, url: anilistGQLURL}
}

func sleepErr(ctx context.Context, d time.Duration) error {
	if d <= 0 {
		return ctx.Err()
	}
	t := time.NewTimer(d)
	defer t.Stop()
	select {
	case <-ctx.Done():
		return ctx.Err()
	case <-t.C:
		return nil
	}
}

// interval is the wait between requests: 80% of the per-minute budget, and
// half as long again for every time that was still too fast.
func (p *alPacer) interval() time.Duration {
	limit := p.limit
	if limit <= 0 {
		limit = 30
	}
	return time.Duration(float64(time.Minute) / (0.8 * float64(limit)) * (1 + 0.5*float64(p.slow)))
}

// errAniListGraphQL is a GraphQL-level error (e.g. "User not found").
type errAniListGraphQL struct{ msg string }

func (e errAniListGraphQL) Error() string { return "anilist: " + e.msg }

// errAniListTemporary is a problem that usually goes away by itself: no
// connection, a timeout, or AniList being down.
type errAniListTemporary struct{ error }

func (e errAniListTemporary) Unwrap() error { return e.error }

// alRetry is the wait before each new try after a temporary problem.
var alRetry = []time.Duration{5 * time.Second, 15 * time.Second, 30 * time.Second, time.Minute, 2 * time.Minute}

// gql runs one query, paced, and decodes data into out. It waits out rate
// limits until ctx ends, and tries again after temporary problems.
func (p *alPacer) gql(ctx context.Context, token, query string, vars map[string]any, out any) error {
	limited, failed := 0, 0
	for {
		if wait := p.interval() - time.Since(p.last); wait > 0 {
			if err := p.sleep(ctx, wait); err != nil {
				return err
			}
		}
		if cd := anilistCooldown(); cd > 0 {
			if err := p.sleep(ctx, cd+2*time.Second); err != nil {
				return err
			}
			continue
		}
		p.last = time.Now()
		p.count++
		err := p.post(ctx, token, query, vars, out)
		var temporary errAniListTemporary
		var wait time.Duration
		switch {
		case err == nil:
			return nil
		case ctx.Err() != nil:
			return ctx.Err()
		case errors.Is(err, errAniListRateLimited):
			// wrappedDo paused all AniList calls; that's waited out above.
			// Refused again after that: wait longer each time.
			p.slow = min(p.slow+1, 3)
			wait = time.Duration(min(limited, 4)) * 30 * time.Second
			limited++
			logAppend(fmt.Sprintf("wrapped: AniList is busy, going on in %s", (max(anilistCooldown(), 0) + wait).Round(time.Second)))
		case errors.As(err, &temporary) && failed < len(alRetry):
			wait = alRetry[failed]
			failed++
			logAppend(fmt.Sprintf("wrapped: %s; trying again in %s", err.Error(), wait))
		default:
			return err
		}
		if err := p.sleep(ctx, wait); err != nil {
			return err
		}
	}
}

func (p *alPacer) post(ctx context.Context, token, query string, vars map[string]any, out any) error {
	body, _ := json.Marshal(map[string]any{"query": query, "variables": vars})
	req, err := http.NewRequestWithContext(ctx, "POST", p.url, bytes.NewReader(body))
	if err != nil {
		return err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Accept", "application/json")
	if p.ua != "" {
		req.Header.Set("User-Agent", p.ua)
	}
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	resp, err := wrappedDo(req)
	if errors.Is(err, errAniListRateLimited) {
		return err
	}
	if err != nil {
		return errAniListTemporary{err}
	}
	defer resp.Body.Close()
	if n, err := strconv.Atoi(resp.Header.Get("X-RateLimit-Limit")); err == nil && n > 0 {
		p.limit = n
	}
	data, err := io.ReadAll(io.LimitReader(resp.Body, 64<<20))
	if err != nil {
		return errAniListTemporary{err}
	}
	// AniList also answers 403 while its API is switched off for maintenance.
	if s := resp.StatusCode; s >= 500 || s == http.StatusForbidden || s == http.StatusRequestTimeout {
		return errAniListTemporary{fmt.Errorf("anilist http %d", s)}
	}
	var env struct {
		Data   json.RawMessage `json:"data"`
		Errors []struct {
			Message string `json:"message"`
			Status  int    `json:"status"`
		} `json:"errors"`
	}
	if err := json.Unmarshal(data, &env); err != nil {
		if resp.StatusCode != http.StatusOK {
			return fmt.Errorf("anilist http %d", resp.StatusCode)
		}
		return errAniListTemporary{fmt.Errorf("anilist: bad response: %w", err)}
	}
	if len(env.Errors) > 0 {
		if env.Errors[0].Status == http.StatusTooManyRequests {
			anilistPauseFor(time.Minute)
			return errAniListRateLimited
		}
		return errAniListGraphQL{env.Errors[0].Message}
	}
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("anilist http %d", resp.StatusCode)
	}
	if out == nil {
		return nil
	}
	return json.Unmarshal(env.Data, out)
}

// wrappedDo is anilistDo with the longer-timeout client: it honours and
// sets the shared AniList pause.
func wrappedDo(req *http.Request) (*http.Response, error) {
	if anilistCooldown() > 0 {
		return nil, errAniListRateLimited
	}
	resp, err := wrappedClient.Do(req)
	if err != nil {
		return nil, err
	}
	if resp.StatusCode == http.StatusTooManyRequests {
		wait := time.Minute
		if s, err := strconv.Atoi(resp.Header.Get("Retry-After")); err == nil && s > 0 {
			wait = time.Duration(s) * time.Second
		}
		anilistPauseFor(wait)
		_, _ = io.Copy(io.Discard, resp.Body)
		resp.Body.Close()
		return nil, errAniListRateLimited
	}
	return resp, nil
}

// ---------------------------------------------------------------------------
// AniList data
// ---------------------------------------------------------------------------

type alFuzzy struct {
	Year  *int `json:"year"`
	Month *int `json:"month"`
	Day   *int `json:"day"`
}

type alName struct {
	Full string `json:"full"`
}

type alImage struct {
	Large string `json:"large"`
}

type alMedia struct {
	ID    int `json:"id"`
	Title struct {
		Romaji  string `json:"romaji"`
		English string `json:"english"`
		Native  string `json:"native"`
	} `json:"title"`
	CoverImage struct {
		Large string `json:"large"`
		Color string `json:"color"`
	} `json:"coverImage"`
	Format     string `json:"format"`
	Episodes   int    `json:"episodes"`
	Chapters   int    `json:"chapters"`
	Duration   int    `json:"duration"`
	Season     string `json:"season"`
	SeasonYear int    `json:"seasonYear"`
	StartDate  struct {
		Year int `json:"year"`
	} `json:"startDate"`
	Genres     []string `json:"genres"`
	Popularity int      `json:"popularity"`
	MeanScore  int      `json:"meanScore"`
	IsAdult    bool     `json:"isAdult"`
	Studios    struct {
		Edges []struct {
			IsMain bool `json:"isMain"`
			Node   struct {
				ID                int    `json:"id"`
				Name              string `json:"name"`
				IsAnimationStudio bool   `json:"isAnimationStudio"`
			} `json:"node"`
		} `json:"edges"`
	} `json:"studios"`
}

func (m *alMedia) title() string {
	return strings.TrimSpace(util.FirstNonEmpty(strings.TrimSpace(m.Title.English), m.Title.Romaji, m.Title.Native))
}

type alEntry struct {
	ID     int     `json:"id"`
	Status string  `json:"status"`
	Score  float64 `json:"score"` // 0-100
	// The same score in AniList's other formats (AniList converts them).
	Score10D    float64 `json:"s10d"`
	Score10     float64 `json:"s10"`
	Score5      float64 `json:"s5"`
	Score3      float64 `json:"s3"`
	Progress    int     `json:"progress"`
	Repeat      int     `json:"repeat"`
	Private     bool    `json:"private"`
	StartedAt   alFuzzy `json:"startedAt"`
	CompletedAt alFuzzy `json:"completedAt"`
	CreatedAt   int64   `json:"createdAt"`
	UpdatedAt   int64   `json:"updatedAt"`
	Media       alMedia `json:"media"`
}

type alViewer struct {
	ID        int     `json:"id"`
	Name      string  `json:"name"`
	Avatar    alImage `json:"avatar"`
	CreatedAt int64   `json:"createdAt"`
	Options   struct {
		DisplayAdultContent  bool `json:"displayAdultContent"`
		DisabledListActivity []struct {
			Type     string `json:"type"`
			Disabled bool   `json:"disabled"`
		} `json:"disabledListActivity"`
	} `json:"options"`
	MediaListOptions struct {
		ScoreFormat string `json:"scoreFormat"` // POINT_100, POINT_10_DECIMAL, POINT_10, POINT_5, POINT_3
	} `json:"mediaListOptions"`
	Statistics struct {
		Anime struct {
			MinutesWatched int `json:"minutesWatched"`
			Genres         []struct {
				Genre          string `json:"genre"`
				Count          int    `json:"count"`
				MinutesWatched int    `json:"minutesWatched"`
			} `json:"genres"`
			StartYears []alStartYear `json:"startYears"`
		} `json:"anime"`
		Manga struct {
			StartYears []alStartYear `json:"startYears"`
		} `json:"manga"`
	} `json:"statistics"`
}

// alStartYear is AniList's own total for the titles started in one year.
type alStartYear struct {
	StartYear      int `json:"startYear"`
	Count          int `json:"count"`
	MinutesWatched int `json:"minutesWatched"`
	ChaptersRead   int `json:"chaptersRead"`
}

type alActivity struct {
	ID        int     `json:"id"`
	Type      string  `json:"type"` // ANIME_LIST, MANGA_LIST
	Status    string  `json:"status"`
	Progress  *string `json:"progress"`
	CreatedAt int64   `json:"createdAt"`
	Media     struct {
		ID int `json:"id"`
	} `json:"media"`
}

type alPerson struct {
	Gender string  `json:"gender"` // characters only
	ID     int     `json:"id"`
	Name   alName  `json:"name"`
	Image  alImage `json:"image"`
}

type alCredits struct {
	ID         int `json:"id"`
	Characters struct {
		Edges []struct {
			Role        string     `json:"role"`
			Node        alPerson   `json:"node"`
			VoiceActors []alPerson `json:"voiceActors"`
		} `json:"edges"`
	} `json:"characters"`
	Staff struct {
		Edges []struct {
			Role string   `json:"role"`
			Node alPerson `json:"node"`
		} `json:"edges"`
	} `json:"staff"`
}

// alData is everything fetched from AniList for one Wrapped.
type alData struct {
	Viewer     alViewer
	Anime      []alEntry
	Manga      []alEntry
	Activities []alActivity
	Credits    map[int]*alCredits
	Details    map[int]*alDetails
	Airing     map[int]map[int]int64 // media -> episode -> unix time it aired
}

const alMediaFields = `id title { romaji english native } coverImage { large color } format episodes chapters duration
 season seasonYear startDate { year } genres popularity meanScore isAdult
 studios { edges { isMain node { id name isAnimationStudio } } }`

const alViewerQuery = `query { Viewer { id name avatar { large } createdAt
 options { displayAdultContent disabledListActivity { type disabled } } mediaListOptions { scoreFormat }
 statistics { anime { minutesWatched genres(limit: 25, sort: COUNT_DESC) { genre count minutesWatched }
  startYears(limit: 60) { startYear count minutesWatched } } manga { startYears(limit: 60) { startYear chaptersRead } } } } }`

// alUserQuery is the development variant of the Viewer query for a public
// list (no token): it can't see options or private entries.
const alUserQuery = `query($name: String) { User(name: $name) { id name avatar { large } createdAt mediaListOptions { scoreFormat }
 statistics { anime { minutesWatched genres(limit: 25, sort: COUNT_DESC) { genre count minutesWatched }
  startYears(limit: 60) { startYear count minutesWatched } } manga { startYears(limit: 60) { startYear chaptersRead } } } } }`

const alCollectionQuery = `query($u: Int, $t: MediaType) { MediaListCollection(userId: $u, type: $t, forceSingleCompletedList: true) {
 lists { entries { id status score(format: POINT_100)
 s10d: score(format: POINT_10_DECIMAL) s10: score(format: POINT_10) s5: score(format: POINT_5) s3: score(format: POINT_3) progress repeat private
 startedAt { year month day } completedAt { year month day } createdAt updatedAt
 media { ` + alMediaFields + ` } } } } }`

const alActivitiesQuery = `query($u: Int, $p: Int, $from: Int, $to: Int) { Page(page: $p, perPage: 50) { pageInfo { hasNextPage }
 activities(userId: $u, type_in: [ANIME_LIST, MANGA_LIST], createdAt_greater: $from, createdAt_lesser: $to, sort: ID) {
 ... on ListActivity { id type status progress createdAt media { id } } } } }`

const alCreditsQuery = `query($ids: [Int], $p: Int) { Page(page: $p, perPage: 50) { pageInfo { hasNextPage } media(id_in: $ids) { id
 characters(sort: [ROLE, RELEVANCE, ID], perPage: 10) { edges { role node { id name { full } gender image { large } }
 voiceActors(language: JAPANESE, sort: [RELEVANCE, ID]) { id name { full } image { large } } } }
 staff(sort: [RELEVANCE, ID], perPage: 25) { edges { role node { id name { full } image { large } } } } } } }`

// alDetails are the extras of the year's shows only (too much for whole lists).
type alDetails struct {
	ID   int `json:"id"`
	Tags []struct {
		Name             string `json:"name"`
		Rank             int    `json:"rank"`
		Category         string `json:"category"`
		IsGeneralSpoiler bool   `json:"isGeneralSpoiler"`
		IsMediaSpoiler   bool   `json:"isMediaSpoiler"`
		IsAdult          bool   `json:"isAdult"`
	} `json:"tags"`
	Stats struct {
		StatusDistribution []struct {
			Status string `json:"status"`
			Amount int    `json:"amount"`
		} `json:"statusDistribution"`
	} `json:"stats"`
}

const alDetailsQuery = `query($ids: [Int]) { Page(perPage: 50) { media(id_in: $ids) { id
 tags { name rank category isGeneralSpoiler isMediaSpoiler isAdult } stats { statusDistribution { status amount } } } } }`

const alAiringQuery = `query($ids: [Int], $p: Int, $from: Int, $to: Int) { Page(page: $p, perPage: 50) { pageInfo { hasNextPage }
 airingSchedules(mediaId_in: $ids, airingAt_greater: $from, airingAt_lesser: $to, sort: TIME) { episode airingAt mediaId } } }`

const alPublicMediaQuery = `query($ids: [Int], $p: Int) { Page(page: $p, perPage: 50) { pageInfo { hasNextPage } media(id_in: $ids) { ` + alMediaFields + ` } } }`

// fetchViewer gets the signed-in user (or, in development, a public user).
func (p *alPacer) fetchViewer(ctx context.Context, token, devUser string) (alViewer, error) {
	if devUser != "" {
		var out struct {
			User alViewer `json:"User"`
		}
		err := p.gql(ctx, "", alUserQuery, map[string]any{"name": devUser}, &out)
		return out.User, err
	}
	var out struct {
		Viewer alViewer `json:"Viewer"`
	}
	err := p.gql(ctx, token, alViewerQuery, nil, &out)
	if err == nil && out.Viewer.ID == 0 {
		err = errors.New("anilist: no viewer")
	}
	return out.Viewer, err
}

// fetchCollection gets a whole list (status lists and custom lists),
// deduplicated by entry.
func (p *alPacer) fetchCollection(ctx context.Context, token string, userID int, typ string) ([]alEntry, error) {
	var out struct {
		MediaListCollection struct {
			Lists []struct {
				Entries []alEntry `json:"entries"`
			} `json:"lists"`
		} `json:"MediaListCollection"`
	}
	if err := p.gql(ctx, token, alCollectionQuery, map[string]any{"u": userID, "t": typ}, &out); err != nil {
		return nil, err
	}
	seen := map[int]bool{}
	var list []alEntry
	for _, l := range out.MediaListCollection.Lists {
		for _, e := range l.Entries {
			if e.ID == 0 || seen[e.ID] {
				continue
			}
			seen[e.ID] = true
			list = append(list, e)
		}
	}
	return list, nil
}

// fetchActivities gets the user's list activities between two unix times.
// Pages go 50 at a time; past AniList's depth limit (5000 entries) it starts
// again from the last time seen, deduplicating by ID.
func (p *alPacer) fetchActivities(ctx context.Context, token string, userID int, from, to int64) ([]alActivity, error) {
	seen := map[int]bool{}
	var all []alActivity
	for page := 1; ; page++ {
		if page > 100 {
			if len(all) == 0 {
				break
			}
			from = all[len(all)-1].CreatedAt - 1
			page = 1
		}
		var out struct {
			Page struct {
				PageInfo struct {
					HasNextPage bool `json:"hasNextPage"`
				} `json:"pageInfo"`
				Activities []alActivity `json:"activities"`
			} `json:"Page"`
		}
		vars := map[string]any{"u": userID, "p": page, "from": from, "to": to}
		if err := p.gql(ctx, token, alActivitiesQuery, vars, &out); err != nil {
			return nil, err
		}
		added := 0
		for _, a := range out.Page.Activities {
			if a.ID == 0 || seen[a.ID] {
				continue
			}
			seen[a.ID] = true
			all = append(all, a)
			added++
		}
		if !out.Page.PageInfo.HasNextPage || (added == 0 && page == 1) {
			break
		}
	}
	return all, nil
}

// fetchCredits gets characters, voice actors and staff for media IDs.
func (p *alPacer) fetchCredits(ctx context.Context, token string, ids []int) (map[int]*alCredits, error) {
	res := map[int]*alCredits{}
	for i := 0; i < len(ids); i += 50 {
		chunk := ids[i:min(i+50, len(ids))]
		var out struct {
			Page struct {
				Media []*alCredits `json:"media"`
			} `json:"Page"`
		}
		if err := p.gql(ctx, token, alCreditsQuery, map[string]any{"ids": chunk, "p": 1}, &out); err != nil {
			return nil, err
		}
		for _, m := range out.Page.Media {
			if m != nil {
				res[m.ID] = m
			}
		}
	}
	return res, nil
}

// fetchDetails gets tags and list statistics for media IDs.
func (p *alPacer) fetchDetails(ctx context.Context, ids []int) (map[int]*alDetails, error) {
	res := map[int]*alDetails{}
	for i := 0; i < len(ids); i += 50 {
		var out struct {
			Page struct {
				Media []*alDetails `json:"media"`
			} `json:"Page"`
		}
		if err := p.gql(ctx, "", alDetailsQuery, map[string]any{"ids": ids[i:min(i+50, len(ids))]}, &out); err != nil {
			return nil, err
		}
		for _, m := range out.Page.Media {
			if m != nil {
				res[m.ID] = m
			}
		}
	}
	return res, nil
}

// fetchAiring gets when each episode of these shows aired, between two unix
// times. It stops after 12 pages (600 episodes).
func (p *alPacer) fetchAiring(ctx context.Context, ids []int, from, to int64) (map[int]map[int]int64, error) {
	res := map[int]map[int]int64{}
	if len(ids) == 0 {
		return res, nil
	}
	for page := 1; page <= 12; page++ {
		var out struct {
			Page struct {
				PageInfo struct {
					HasNextPage bool `json:"hasNextPage"`
				} `json:"pageInfo"`
				AiringSchedules []struct {
					Episode  int   `json:"episode"`
					AiringAt int64 `json:"airingAt"`
					MediaID  int   `json:"mediaId"`
				} `json:"airingSchedules"`
			} `json:"Page"`
		}
		if err := p.gql(ctx, "", alAiringQuery, map[string]any{"ids": ids, "p": page, "from": from, "to": to}, &out); err != nil {
			return nil, err
		}
		for _, n := range out.Page.AiringSchedules {
			if res[n.MediaID] == nil {
				res[n.MediaID] = map[int]int64{}
			}
			res[n.MediaID][n.Episode] = n.AiringAt
		}
		if !out.Page.PageInfo.HasNextPage {
			break
		}
	}
	return res, nil
}

// fetchPublicMedia looks up titles and covers by ID (no account; only the
// IDs are sent).
func (p *alPacer) fetchPublicMedia(ctx context.Context, ids []int) (map[int]*alMedia, error) {
	res := map[int]*alMedia{}
	for i := 0; i < len(ids); i += 50 {
		chunk := ids[i:min(i+50, len(ids))]
		var out struct {
			Page struct {
				Media []*alMedia `json:"media"`
			} `json:"Page"`
		}
		if err := p.gql(ctx, "", alPublicMediaQuery, map[string]any{"ids": chunk, "p": 1}, &out); err != nil {
			return nil, err
		}
		for _, m := range out.Page.Media {
			if m != nil {
				res[m.ID] = m
			}
		}
	}
	return res, nil
}

// ---------------------------------------------------------------------------
// Images
// ---------------------------------------------------------------------------

// wrappedImage is one downloaded image of a frozen Wrapped.
type wrappedImage struct {
	Type string `json:"type"`
	Data []byte `json:"data"`
}

var errImageMissing = errors.New("image not found")

// allowedImageHost reports whether an image URL may be fetched: only
// AniList's own hosts (the privacy promise: AniList and AnimeThemes only).
func allowedImageHost(raw string) bool {
	u, err := url.Parse(raw)
	if err != nil || u.Scheme != "https" {
		return false
	}
	h := strings.ToLower(u.Hostname())
	return h == "anilist.co" || strings.HasSuffix(h, ".anilist.co")
}

// downloadImage fetches one image. A 404 is errImageMissing (the image
// doesn't exist: draw a placeholder); anything else is a real failure.
func downloadImage(ctx context.Context, raw, ua string) (*wrappedImage, error) {
	if !allowedImageHost(raw) {
		return nil, errImageMissing
	}
	req, err := http.NewRequestWithContext(ctx, "GET", raw, nil)
	if err != nil {
		return nil, err
	}
	if ua != "" {
		req.Header.Set("User-Agent", ua)
	}
	resp, err := wrappedClient.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	switch {
	case resp.StatusCode == http.StatusNotFound || resp.StatusCode == http.StatusGone:
		return nil, errImageMissing
	case resp.StatusCode != http.StatusOK:
		return nil, fmt.Errorf("image http %d", resp.StatusCode)
	}
	data, err := io.ReadAll(io.LimitReader(resp.Body, 4<<20+1))
	if err != nil {
		return nil, err
	}
	if len(data) > 4<<20 {
		return nil, errImageMissing // absurdly large: skip it
	}
	typ := http.DetectContentType(data)
	if !strings.HasPrefix(typ, "image/") {
		return nil, errImageMissing
	}
	return &wrappedImage{Type: typ, Data: data}, nil
}
