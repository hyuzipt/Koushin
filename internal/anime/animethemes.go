package anime

// animethemes.go looks up the openings and endings of the anime being
// watched on AnimeThemes (https://animethemes.moe), so the tray can show the
// OP/ED of the current episode.
//
// It uses AnimeThemes' GraphQL API (the JSON:API at api.animethemes.moe is
// deprecated). Each anime is looked up once when it's identified, then
// cached in memory and in %AppData%\Koushin\animethemes.json; nothing polls.
// Only the AniList ID is sent.

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"

	"koushin/internal/config"
	"koushin/internal/stats"
	"koushin/internal/util"
)

var animeThemesGQLURL = "https://graphql.animethemes.moe/" // a variable for tests

const (
	themesTTL        = 7 * 24 * time.Hour // found: themes of airing shows get added over time
	themesMissingTTL = 3 * 24 * time.Hour // not on AnimeThemes (yet)
	themesMaxCached  = 400                // anime kept in the disk cache
	themesTimeout    = 10 * time.Second
	themesMaxBody    = 4 << 20
)

// AnimeThemes is what Koushin keeps of an anime's AnimeThemes entry.
type AnimeThemes struct {
	AniID   int       `json:"ani"`
	URL     string    `json:"url,omitempty"` // https://animethemes.moe/anime/<slug>
	Themes  []Theme   `json:"themes,omitempty"`
	Missing bool      `json:"missing,omitempty"` // AnimeThemes has no entry for it
	Fetched time.Time `json:"fetched"`
}

type Theme struct {
	ID      int          `json:"id"`
	Type    string       `json:"type"` // "OP" or "ED"
	Slug    string       `json:"slug"` // "OP1"
	Group   bool         `json:"group,omitempty"`
	Song    string       `json:"song,omitempty"`
	Artist  string       `json:"artist,omitempty"`
	Entries []ThemeEntry `json:"entries,omitempty"`
}

type ThemeEntry struct {
	Version  int    `json:"v,omitempty"`
	Episodes string `json:"eps,omitempty"`
	Page     string `json:"page,omitempty"`  // its best video's page: "OP2v2-NCBD1080"
	Audio    string `json:"audio,omitempty"` // its best video's audio file (Wrapped)
}

// themesCacheVersion is 3 since entries have their page and audio (0.4.0); an
// older cache is looked up again.
const themesCacheVersion = 3

var themesCache = struct {
	mu        sync.Mutex
	loaded    bool
	byID      map[int]*AnimeThemes
	inflight  map[int]bool
	failCount map[int]int
	retryAt   map[int]time.Time // per anime, after errors
	pauseTill time.Time         // all requests, after a 429 / exhausted limit
}{
	byID:      map[int]*AnimeThemes{},
	inflight:  map[int]bool{},
	failCount: map[int]int{},
	retryAt:   map[int]time.Time{},
}

func themesCachePath() string { return filepath.Join(util.AppDataDir(), "animethemes.json") }

type themesCacheFile struct {
	V     int            `json:"v"`
	Anime []*AnimeThemes `json:"anime"`
}

// loadThemesCacheLocked reads the disk cache once. Caller holds the lock.
func loadThemesCacheLocked() {
	if themesCache.loaded {
		return
	}
	themesCache.loaded = true
	b, err := os.ReadFile(themesCachePath())
	if err != nil {
		return
	}
	var f themesCacheFile
	if json.Unmarshal(b, &f) != nil || f.V != themesCacheVersion {
		return
	}
	for _, a := range f.Anime {
		if a != nil && a.AniID > 0 {
			themesCache.byID[a.AniID] = a
		}
	}
}

// saveThemesCacheLocked writes the cache, keeping the most recent entries.
// Caller holds the lock.
func saveThemesCacheLocked() {
	list := make([]*AnimeThemes, 0, len(themesCache.byID))
	for _, a := range themesCache.byID {
		list = append(list, a)
	}
	sort.Slice(list, func(i, j int) bool { return list[i].Fetched.After(list[j].Fetched) })
	if len(list) > themesMaxCached {
		for _, a := range list[themesMaxCached:] {
			delete(themesCache.byID, a.AniID)
		}
		list = list[:themesMaxCached]
	}
	b, err := json.Marshal(themesCacheFile{V: themesCacheVersion, Anime: list})
	if err != nil {
		return
	}
	tmp := themesCachePath() + ".tmp"
	if err := os.WriteFile(tmp, b, 0600); err != nil {
		return
	}
	if err := os.Rename(tmp, themesCachePath()); err != nil {
		util.Log("animethemes: saving cache: ", err.Error())
	}
}

func (a *AnimeThemes) fresh(now time.Time) bool {
	ttl := themesTTL
	if a.Missing {
		ttl = themesMissingTTL
	}
	return now.Sub(a.Fetched) < ttl
}

// GetThemes returns the themes of an anime: from the cache when fresh,
// otherwise looked up once. While backing off after errors the stale cache
// (or nil) is returned without a request.
func GetThemes(ctx context.Context, aniID int, ua string) (*AnimeThemes, error) {
	if aniID <= 0 {
		return nil, errors.New("no AniList ID")
	}
	now := time.Now()
	themesCache.mu.Lock()
	loadThemesCacheLocked()
	cached := themesCache.byID[aniID]
	switch {
	case cached != nil && cached.fresh(now):
		themesCache.mu.Unlock()
		return cached, nil
	case themesCache.inflight[aniID]:
		themesCache.mu.Unlock()
		return cached, errors.New("lookup already running")
	case now.Before(themesCache.pauseTill):
		themesCache.mu.Unlock()
		return cached, errors.New("rate limited, waiting")
	case now.Before(themesCache.retryAt[aniID]):
		themesCache.mu.Unlock()
		return cached, errors.New("backing off after an earlier error")
	}
	themesCache.inflight[aniID] = true
	themesCache.mu.Unlock()

	a, err := fetchAnimeThemes(ctx, aniID, ua)

	themesCache.mu.Lock()
	defer themesCache.mu.Unlock()
	delete(themesCache.inflight, aniID)
	if err != nil {
		// 5 min, 30 min, then 2 h between retries for this anime.
		n := themesCache.failCount[aniID]
		themesCache.failCount[aniID] = n + 1
		wait := []time.Duration{5 * time.Minute, 30 * time.Minute, 2 * time.Hour}[min(n, 2)]
		themesCache.retryAt[aniID] = time.Now().Add(wait)
		return cached, err
	}
	delete(themesCache.failCount, aniID)
	delete(themesCache.retryAt, aniID)
	themesCache.byID[aniID] = a
	saveThemesCacheLocked()
	return a, nil
}

func themesPause(d time.Duration) {
	themesCache.mu.Lock()
	if until := time.Now().Add(d); until.After(themesCache.pauseTill) {
		themesCache.pauseTill = until
	}
	themesCache.mu.Unlock()
}

const animeThemesQuery = `query ($id: Int!) {
  findAnimeByExternalSite(site: ANILIST, id: [$id]) {
    siteUrl
    resources(site: ANILIST) { nodes { externalId } }
    animethemes {
      id type sequence slug
      group { slug }
      song { title { romaji native } performances { alias relevance artist { name { main } } } }
      animethemeentries { version episodes videos { nodes { tags priority audio { link } } } }
    }
  }
}`

type atVideo struct {
	Tags     string `json:"tags"`     // "NCBD1080", empty for a plain TV rip
	Priority int    `json:"priority"` // AnimeThemes' own ranking, higher is better
	Audio    *struct {
		Link string `json:"link"`
	} `json:"audio"`
}

type atResponse struct {
	Data struct {
		Find []struct {
			SiteURL   string `json:"siteUrl"`
			Resources struct {
				Nodes []struct {
					ExternalID int `json:"externalId"`
				} `json:"nodes"`
			} `json:"resources"`
			Themes []struct {
				ID       int    `json:"id"`
				Type     string `json:"type"`
				Sequence *int   `json:"sequence"`
				Slug     string `json:"slug"`
				Group    *struct {
					Slug string `json:"slug"`
				} `json:"group"`
				Song *struct {
					Title struct {
						Romaji string `json:"romaji"`
						Native string `json:"native"`
					} `json:"title"`
					Performances []struct {
						Alias     string `json:"alias"`
						Relevance int    `json:"relevance"`
						Artist    struct {
							Name struct {
								Main string `json:"main"`
							} `json:"name"`
						} `json:"artist"`
					} `json:"performances"`
				} `json:"song"`
				Entries []struct {
					Version  int     `json:"version"`
					Episodes *string `json:"episodes"`
					Videos   struct {
						Nodes []atVideo `json:"nodes"`
					} `json:"videos"`
				} `json:"animethemeentries"`
			} `json:"animethemes"`
		} `json:"findAnimeByExternalSite"`
	} `json:"data"`
	Errors []struct {
		Message string `json:"message"`
	} `json:"errors"`
}

// fetchAnimeThemes makes the one request for an anime.
func fetchAnimeThemes(ctx context.Context, aniID int, ua string) (*AnimeThemes, error) {
	ctx, cancel := context.WithTimeout(ctx, themesTimeout)
	defer cancel()
	body, _ := json.Marshal(map[string]any{"query": animeThemesQuery, "variables": map[string]any{"id": aniID}})
	req, err := http.NewRequestWithContext(ctx, "POST", animeThemesGQLURL, bytes.NewReader(body))
	if err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Accept", "application/json")
	req.Header.Set("User-Agent", ua)
	resp, err := config.HTTPClient.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()

	if resp.StatusCode == http.StatusTooManyRequests {
		wait := time.Minute
		if s, err := strconv.Atoi(resp.Header.Get("Retry-After")); err == nil && s > 0 {
			wait = time.Duration(s) * time.Second
		}
		themesPause(wait)
		return nil, fmt.Errorf("animethemes rate limited for %s", wait)
	}
	if resp.Header.Get("X-RateLimit-Remaining") == "0" {
		themesPause(time.Minute)
	}
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("animethemes http %d", resp.StatusCode)
	}
	var r atResponse
	if err := json.NewDecoder(io.LimitReader(resp.Body, themesMaxBody)).Decode(&r); err != nil {
		return nil, fmt.Errorf("animethemes: bad response: %w", err)
	}
	if len(r.Errors) > 0 {
		return nil, fmt.Errorf("animethemes: %s", r.Errors[0].Message)
	}

	out := &AnimeThemes{AniID: aniID, Fetched: time.Now()}
	for _, a := range r.Data.Find {
		// Only trust an entry that really links this AniList ID.
		linked := false
		for _, n := range a.Resources.Nodes {
			linked = linked || n.ExternalID == aniID
		}
		if !linked || !strings.HasPrefix(a.SiteURL, "https://animethemes.moe/") {
			continue
		}
		out.URL = a.SiteURL
		for _, t := range a.Themes {
			if t.Type != "OP" && t.Type != "ED" {
				continue
			}
			th := Theme{ID: t.ID, Type: t.Type, Slug: t.Slug, Group: t.Group != nil}
			if th.Slug == "" {
				th.Slug = t.Type
				if t.Sequence != nil {
					th.Slug += strconv.Itoa(*t.Sequence)
				}
			}
			if t.Song != nil {
				th.Song = util.FirstNonEmpty(t.Song.Title.Romaji, t.Song.Title.Native)
				th.Artist = joinArtists(t.Song.Performances)
			}
			seq, group := 1, "" // AnimeThemes shows a theme without a number as 1
			if t.Sequence != nil && *t.Sequence > 0 {
				seq = *t.Sequence
			}
			if t.Group != nil {
				group = t.Group.Slug
			}
			for _, e := range t.Entries {
				eps := ""
				if e.Episodes != nil {
					eps = strings.TrimSpace(*e.Episodes)
				}
				th.Entries = append(th.Entries, ThemeEntry{Version: e.Version, Episodes: eps,
					Page: themePage(t.Type, seq, e.Version, group, e.Videos.Nodes), Audio: themeAudio(e.Videos.Nodes)})
			}
			out.Themes = append(out.Themes, th)
		}
		break
	}
	out.Missing = out.URL == ""
	return out, nil
}

// themePage is the last part of the address of an entry's best video, or ""
// without one. animethemes.moe only has pages for videos, and only under the
// exact name <OP|ED><#>[v#][-<Group>][-<Tags>]: "OP2" is a 404 when its video
// is "OP2-NCBD1080".
func themePage(typ string, seq, version int, group string, videos []atVideo) string {
	if len(videos) == 0 {
		return ""
	}
	best := videos[0]
	for _, v := range videos[1:] {
		if v.Priority > best.Priority {
			best = v
		}
	}
	p := typ + strconv.Itoa(seq)
	if version > 1 {
		p += "v" + strconv.Itoa(version)
	}
	if group != "" {
		p += "-" + group
	}
	if best.Tags != "" {
		p += "-" + best.Tags
	}
	return p
}

// themeAudio is the address of the best video's audio file, or "".
func themeAudio(videos []atVideo) string {
	best, link := 0, ""
	for _, v := range videos {
		if v.Audio != nil && AllowedAudioHost(v.Audio.Link) && (link == "" || v.Priority > best) {
			best, link = v.Priority, v.Audio.Link
		}
	}
	return link
}

// joinArtists lists the distinct performers by relevance ("A, B & C").
func joinArtists(ps []struct {
	Alias     string `json:"alias"`
	Relevance int    `json:"relevance"`
	Artist    struct {
		Name struct {
			Main string `json:"main"`
		} `json:"name"`
	} `json:"artist"`
}) string {
	sort.SliceStable(ps, func(i, j int) bool { return ps[i].Relevance < ps[j].Relevance })
	var names []string
	seen := map[string]bool{}
	for _, p := range ps {
		n := strings.TrimSpace(util.FirstNonEmpty(p.Alias, p.Artist.Name.Main))
		if n != "" && !seen[n] {
			seen[n] = true
			names = append(names, n)
		}
	}
	switch len(names) {
	case 0:
		return ""
	case 1:
		return names[0]
	}
	return strings.Join(names[:len(names)-1], ", ") + " & " + names[len(names)-1]
}

// ---------------------------------------------------------------------------
// Which themes belong to an episode
// ---------------------------------------------------------------------------

// EpisodeTheme is a theme shown for the current episode.
type EpisodeTheme struct {
	stats.ThemeRef
	URL      string // its AnimeThemes page
	AnimeURL string // the anime's page, if that one is gone
}

var episodeRangeRe = regexp.MustCompile(`^(\d+)\s*(?:-\s*(\d*))?$`)

// parseEpisodes parses AnimeThemes' episode lists: "1-12", "1-7, 9-11",
// "13", "25-" (open end). ok is false when missing or not understood.
func parseEpisodes(s string) (ranges [][2]int, ok bool) {
	s = strings.TrimSpace(s)
	if s == "" {
		return nil, false
	}
	for _, part := range strings.Split(s, ",") {
		m := episodeRangeRe.FindStringSubmatch(strings.TrimSpace(part))
		if m == nil {
			return nil, false
		}
		a, _ := strconv.Atoi(m[1])
		b := a
		if strings.Contains(part, "-") {
			b = 1 << 30
			if m[2] != "" {
				b, _ = strconv.Atoi(m[2])
			}
		}
		if b < a {
			return nil, false
		}
		ranges = append(ranges, [2]int{a, b})
	}
	return ranges, true
}

// ThemesForEpisode picks the OPs/EDs of one episode from AnimeThemes'
// episode ranges. Themes the ranges place in the episode are Exact. When
// that can't be told (no episode number, no ranges), every possible theme
// is returned with Exact false, so nothing is guessed silently.
func ThemesForEpisode(a *AnimeThemes, ep string, totalEps int) []EpisodeTheme {
	if a == nil || a.Missing {
		return nil
	}
	n, err := strconv.Atoi(strings.TrimSpace(ep))
	if err != nil || n <= 0 {
		n = 0
		if totalEps == 1 { // a movie or a single special
			n = 1
		}
	}
	// Alternative versions (dubs...) come in groups; use them only if
	// there's nothing else.
	var main []Theme
	for _, t := range a.Themes {
		if !t.Group {
			main = append(main, t)
		}
	}
	if len(main) == 0 {
		main = a.Themes
	}

	var out []EpisodeTheme
	for _, typ := range []string{"OP", "ED"} {
		var exact, unknown []EpisodeTheme
		for _, t := range main {
			if t.Type != typ {
				continue
			}
			placed, matched, page := false, false, ""
			for _, e := range t.Entries {
				rs, ok := parseEpisodes(e.Episodes)
				if !ok {
					continue
				}
				placed = true
				for _, r := range rs {
					if n > 0 && n >= r[0] && n <= r[1] && !matched {
						matched, page = true, e.Page
					}
				}
			}
			et := EpisodeTheme{
				ThemeRef: stats.ThemeRef{ID: t.ID, Type: t.Type, Slug: t.Slug, Song: t.Song, Artist: t.Artist},
				URL:      themeURL(a, t, page),
				AnimeURL: a.URL,
			}
			switch {
			case matched, n == 1 && totalEps == 1: // a single-episode work has all its themes
				et.Exact = true
				exact = append(exact, et)
			case !placed || n == 0:
				unknown = append(unknown, et)
			}
		}
		if len(exact) > 0 {
			out = append(out, exact...)
		} else {
			out = append(out, unknown...)
		}
	}
	return out
}

// themeURL is the theme's page on animethemes.moe: the given one (of the
// episode's version), else the theme's first, else the anime's page.
func themeURL(a *AnimeThemes, t Theme, page string) string {
	for _, e := range t.Entries {
		page = util.FirstNonEmpty(page, e.Page)
	}
	if page == "" {
		return a.URL
	}
	return strings.TrimRight(a.URL, "/") + "/" + url.PathEscape(page)
}

// WorkingThemeURL is what a click opens: the theme's page, or the anime's
// page when AnimeThemes says the theme's doesn't exist (a video was replaced
// since the lookup). One small request per click; when it can't tell, the
// theme's page is used.
func WorkingThemeURL(ctx context.Context, t EpisodeTheme, ua string) string {
	if t.AnimeURL == "" || t.URL == t.AnimeURL {
		return t.URL
	}
	ctx, cancel := context.WithTimeout(ctx, 3*time.Second)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, http.MethodHead, t.URL, nil)
	if err != nil {
		return t.URL
	}
	req.Header.Set("User-Agent", ua)
	resp, err := config.HTTPClient.Do(req)
	if err != nil {
		return t.URL
	}
	resp.Body.Close()
	if resp.StatusCode == http.StatusNotFound || resp.StatusCode == http.StatusGone {
		util.Log("animethemes: no page at ", t.URL, "; opening the anime's page")
		return t.AnimeURL
	}
	return t.URL
}

// ThemeRefs converts to what statistics record.
func ThemeRefs(list []EpisodeTheme) []stats.ThemeRef {
	if len(list) == 0 {
		return nil
	}
	out := make([]stats.ThemeRef, len(list))
	for i, t := range list {
		out[i] = t.ThemeRef
	}
	return out
}

// AllowedAudioHost reports whether an audio address may be fetched.
func AllowedAudioHost(raw string) bool {
	u, err := url.Parse(raw)
	return err == nil && u.Scheme == "https" && u.User == nil && strings.EqualFold(u.Host, "a.animethemes.moe")
}
