package anilist

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"

	"koushin/internal/anime"
	"koushin/internal/config"
	"koushin/internal/record"
	"koushin/internal/stats"
	"koushin/internal/util"
	"koushin/internal/winapi"
	"koushin/web"
)

var ErrRateLimited = record.ErrRateLimited

// AniList allows roughly 90 requests per minute (sometimes less). When it
// answers 429, or reports that no requests are left, every AniList call is
// paused until the window resets instead of hammering the API.
var anilistLimit struct {
	mu    sync.Mutex
	until time.Time
}

// Cooldown reports how long AniList calls are paused for (0 if not).
func Cooldown() time.Duration {
	anilistLimit.mu.Lock()
	defer anilistLimit.mu.Unlock()
	return time.Until(anilistLimit.until)
}

func PauseFor(d time.Duration) {
	anilistLimit.mu.Lock()
	now := time.Now()
	started := !anilistLimit.until.After(now)
	if until := now.Add(d); until.After(anilistLimit.until) {
		anilistLimit.until = until
	}
	anilistLimit.mu.Unlock()
	if started {
		record.AniList(stats.KindAniListLimit, stats.AniListInfo{WaitSec: d.Seconds()})
	}
}

// anilistDo sends a request to AniList, honouring its rate limit. A 429
// response is turned into ErrRateLimited.
func anilistDo(req *http.Request) (*http.Response, error) {
	if Cooldown() > 0 {
		return nil, ErrRateLimited
	}
	resp, err := config.HTTPClient.Do(req)
	if err != nil {
		return nil, err
	}
	if resp.StatusCode == http.StatusTooManyRequests {
		wait := time.Minute
		if s, err := strconv.Atoi(resp.Header.Get("Retry-After")); err == nil && s > 0 {
			wait = time.Duration(s) * time.Second
		}
		PauseFor(wait)
		_, _ = io.Copy(io.Discard, resp.Body)
		resp.Body.Close()
		return nil, ErrRateLimited
	}
	if resp.Header.Get("X-RateLimit-Remaining") == "0" {
		if reset, err := strconv.ParseInt(resp.Header.Get("X-RateLimit-Reset"), 10, 64); err == nil {
			PauseFor(time.Until(time.Unix(reset, 0)))
		}
	}
	return resp, nil
}

// GraphQL runs a GraphQL query and decodes the JSON response into
// out (which may be nil). token may be empty for public queries.
func GraphQL(ctx context.Context, token, ua, query string, vars map[string]any, out any) error {
	body := map[string]any{"query": query}
	if vars != nil {
		body["variables"] = vars
	}
	bs, _ := json.Marshal(body)
	req, err := http.NewRequestWithContext(ctx, "POST", config.AniListGQLURL, bytes.NewReader(bs))
	if err != nil {
		return err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Accept", "application/json")
	if ua != "" {
		req.Header.Set("User-Agent", ua)
	}
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	resp, err := anilistDo(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		b, _ := io.ReadAll(io.LimitReader(resp.Body, 512))
		return fmt.Errorf("anilist http %d: %s", resp.StatusCode, strings.TrimSpace(string(b)))
	}
	if out == nil {
		_, _ = io.Copy(io.Discard, resp.Body)
		return nil
	}
	return json.NewDecoder(resp.Body).Decode(out)
}

// mediaFields is the set of fields fetched for every anime lookup.
const mediaFields = `id
      title { romaji english native }
      coverImage { large medium }
      startDate { year }
      episodes
      format`

type mediaLite struct {
	ID    int `json:"id"`
	Title struct {
		Romaji  string `json:"romaji"`
		English string `json:"english"`
		Native  string `json:"native"`
	} `json:"title"`
	CoverImage struct {
		Large  string `json:"large"`
		Medium string `json:"medium"`
	} `json:"coverImage"`
	StartDate struct {
		Year int `json:"year"`
	} `json:"startDate"`
	Episodes int    `json:"episodes"`
	Format   string `json:"format"`
}

type anilistResp struct {
	Data struct {
		Page struct {
			Media []mediaLite `json:"media"`
		} `json:"Page"`
	} `json:"data"`
}

const (
	aniStatusCurrent   = "CURRENT"
	aniStatusPlanning  = "PLANNING"
	aniStatusCompleted = "COMPLETED"
	aniStatusDropped   = "DROPPED"
	aniStatusPaused    = "PAUSED"
	aniStatusRepeating = "REPEATING"
)

func pickBest(ms []mediaLite, query string, wantYear, wantSeason int) (n string, c string, i int, totalEps int) {
	if len(ms) == 0 {
		return "", "", 0, 0
	}

	qNorm := anime.NormalizeForTitleMatch(query)
	qTokens := anime.TokenSetForTitleMatch(query)
	qTokN := len(qTokens)

	type scored struct {
		M         mediaLite
		Name      string
		Score     float64
		Exact     bool
		Overlap   int
		TokCount  int
		StartYear int
	}

	scoreMedia := func(m mediaLite) scored {
		variants := []string{m.Title.English, m.Title.Romaji, m.Title.Native}
		best := scored{M: m, Name: MediaTitle(m), Score: 0, Exact: false, Overlap: 0, TokCount: 0, StartYear: m.StartDate.Year}
		for _, v := range variants {
			v = strings.TrimSpace(v)
			if v == "" {
				continue
			}
			vn := anime.NormalizeForTitleMatch(v)
			vt := anime.TokenSetForTitleMatch(v)
			o := anime.OverlapCount(qTokens, vt)
			cov := 0.0
			if qTokN > 0 {
				cov = float64(o) / float64(qTokN)
			}
			jacc := 0.0
			if u := qTokN + len(vt) - o; u > 0 {
				jacc = float64(o) / float64(u)
			}
			exact := qNorm != "" && vn == qNorm
			prefix := qNorm != "" && (strings.HasPrefix(vn, qNorm) || strings.HasPrefix(qNorm, vn))
			s := cov + 0.25*jacc
			if prefix {
				s += 0.15
			}
			if exact {
				s += 1.0
			}
			if s > best.Score {
				best.Score = s
				best.Exact = exact
				best.Overlap = o
				best.TokCount = len(vt)
				best.Name = strings.TrimSpace(v)
			}
		}
		return best
	}

	var cands []scored
	for _, m := range ms {
		s := scoreMedia(m)
		if qTokN > 0 {
			if qTokN >= 2 {
				if s.Overlap < 2 && !s.Exact {
					continue
				}
			} else {
				if s.Overlap < 1 && !s.Exact {
					continue
				}
			}
		}
		cands = append(cands, s)
	}
	if len(cands) == 0 {
		return "", "", 0, 0
	}

	base := cands

	if wantSeason > 0 {
		tv := make([]scored, 0, len(base))
		for _, s := range base {
			if strings.EqualFold(s.M.Format, "TV") {
				tv = append(tv, s)
			}
		}
		if len(tv) > 0 {
			base = tv
		}
	}

	sort.Slice(base, func(i, j int) bool {
		if base[i].Exact != base[j].Exact {
			return base[i].Exact
		}
		if base[i].Score != base[j].Score {
			return base[i].Score > base[j].Score
		}
		if base[i].TokCount != base[j].TokCount {
			return base[i].TokCount < base[j].TokCount
		}

		yi, yj := base[i].StartYear, base[j].StartYear
		if yi == 0 && yj != 0 {
			return false
		}
		if yi != 0 && yj == 0 {
			return true
		}
		if yi != yj {
			return yi < yj
		}
		return base[i].M.ID < base[j].M.ID
	})

	if wantSeason > 0 {
		if wantSeason <= len(base) {
			m := base[wantSeason-1].M
			n = MediaTitle(m)
			return n, m.CoverImage.Large, m.ID, m.Episodes
		}
	}

	if wantYear > 0 {
		for _, s := range base {
			m := s.M
			if m.StartDate.Year == wantYear {
				n = MediaTitle(m)
				return n, m.CoverImage.Large, m.ID, m.Episodes
			}
		}
	}

	m := base[0].M
	n = MediaTitle(m)
	return n, m.CoverImage.Large, m.ID, m.Episodes
}

func Find(ctx context.Context, rawTitle string, wantYear, wantSeason int, ua string) (name, coverURL string, id int, totalEps int, err error) {
	const q = `
query($search: String) {
  Page(perPage: 10) {
    media(search: $search, type: ANIME, sort: [SEARCH_MATCH, START_DATE_DESC]) {
      ` + mediaFields + `
    }
  }
}`
	for _, title := range []string{anime.CleanTitleForSearch(rawTitle), rawTitle} {
		var ar anilistResp
		if err = GraphQL(ctx, "", ua, q, map[string]any{"search": title}, &ar); err != nil {
			if errors.Is(err, ErrRateLimited) {
				return
			}
			continue
		}
		ms := ar.Data.Page.Media
		if len(ms) == 0 {
			err = errors.New("no match on AniList")
			continue
		}
		name, coverURL, id, totalEps = pickBest(ms, title, wantYear, wantSeason)
		if id != 0 {
			return name, coverURL, id, totalEps, nil
		}
		err = errors.New("no acceptable match on AniList")
	}
	if err == nil {
		err = errors.New("no match on AniList")
	}
	return
}

func searchAniList(ctx context.Context, query string, ua string) ([]mediaLite, error) {
	query = strings.TrimSpace(query)
	if query == "" {
		return nil, errors.New("empty query")
	}
	const q = `
query($search: String) {
  Page(perPage: 25) {
    media(search: $search, type: ANIME, sort: [SEARCH_MATCH, START_DATE_DESC]) {
      ` + mediaFields + `
    }
  }
}`
	var ar anilistResp
	if err := GraphQL(ctx, "", ua, q, map[string]any{"search": query}, &ar); err != nil {
		return nil, err
	}
	return ar.Data.Page.Media, nil
}

func MediaByID(ctx context.Context, id int, ua string) (mediaLite, error) {
	if id <= 0 {
		return mediaLite{}, errors.New("invalid id")
	}
	const q = `
query($id: Int) {
  Media(id: $id, type: ANIME) {
    ` + mediaFields + `
  }
}`
	var resp struct {
		Data struct {
			Media *mediaLite `json:"Media"`
		} `json:"data"`
	}
	if err := GraphQL(ctx, "", ua, q, map[string]any{"id": id}, &resp); err != nil {
		return mediaLite{}, err
	}
	if resp.Data.Media == nil {
		return mediaLite{}, errors.New("media not found")
	}
	return *resp.Data.Media, nil
}

func URL(id int) string {
	if id <= 0 {
		return ""
	}
	return fmt.Sprintf("https://anilist.co/anime/%d", id)
}

type anilistRewatchCacheEntry struct {
	Rewatching bool
	CheckedAt  time.Time
}

var anilistRewatchCache = struct {
	mu    sync.Mutex
	byAni map[int]anilistRewatchCacheEntry
}{byAni: make(map[int]anilistRewatchCacheEntry)}

func IsRewatching(ctx context.Context, aniID int) bool {
	if aniID <= 0 {
		return false
	}
	config.Store.Mu.RLock()
	tok := strings.TrimSpace(config.Store.AccessToken)
	uid := config.Store.UserID
	config.Store.Mu.RUnlock()
	if tok == "" || uid <= 0 {
		return false
	}

	anilistRewatchCache.mu.Lock()
	if e, ok := anilistRewatchCache.byAni[aniID]; ok {
		if !e.CheckedAt.IsZero() && time.Since(e.CheckedAt) < 15*time.Minute {
			r := e.Rewatching
			anilistRewatchCache.mu.Unlock()
			return r
		}
	}
	anilistRewatchCache.mu.Unlock()

	c, cancel := context.WithTimeout(ctx, 6*time.Second)
	entry, err := getMediaListEntry(c, tok, uid, aniID)
	cancel()
	if err != nil || entry == nil {
		anilistRewatchCache.mu.Lock()
		anilistRewatchCache.byAni[aniID] = anilistRewatchCacheEntry{Rewatching: false, CheckedAt: time.Now()}
		anilistRewatchCache.mu.Unlock()
		return false
	}

	st := strings.ToUpper(strings.TrimSpace(entry.Status))
	rewatch := st == aniStatusCompleted || st == aniStatusRepeating

	anilistRewatchCache.mu.Lock()
	anilistRewatchCache.byAni[aniID] = anilistRewatchCacheEntry{Rewatching: rewatch, CheckedAt: time.Now()}
	anilistRewatchCache.mu.Unlock()
	return rewatch
}

func MediaTitle(m mediaLite) string {
	name := strings.TrimSpace(m.Title.English)
	if name == "" {
		name = util.FirstNonEmpty(m.Title.Romaji, m.Title.Native)
	}
	return strings.TrimSpace(name)
}

func Login(ctx context.Context) error {
	clientID := config.AniListClientID

	tokenCh := make(chan string, 1)
	errCh := make(chan error, 1)
	srv := &http.Server{ReadHeaderTimeout: 5 * time.Second}
	mux := http.NewServeMux()

	receivedResponse := false
	var responseMu sync.Mutex

	mux.HandleFunc("/callback", func(w http.ResponseWriter, r *http.Request) {
		responseMu.Lock()
		receivedResponse = true
		responseMu.Unlock()

		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		_, _ = w.Write(web.Page("login.html"))
	})

	// The page may post more than once; never block the handler.
	sendErr := func(err error) {
		select {
		case errCh <- err:
		default:
		}
	}

	mux.HandleFunc("/submit", func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost {
			http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
			return
		}
		var body struct {
			Token string `json:"token"`
			Error string `json:"error"`
		}
		if err := json.NewDecoder(r.Body).Decode(&body); err != nil {
			sendErr(fmt.Errorf("failed to decode response: %w", err))
			http.Error(w, "invalid request", http.StatusBadRequest)
			return
		}
		if body.Error != "" {
			sendErr(fmt.Errorf("anilist oauth error: %s", body.Error))
			http.Error(w, "authentication error", http.StatusBadRequest)
			return
		}
		tok := strings.TrimSpace(body.Token)
		if tok == "" {
			sendErr(errors.New("empty access token"))
			http.Error(w, "empty token", http.StatusBadRequest)
			return
		}
		select {
		case tokenCh <- tok:
		default:
		}
		_, _ = w.Write([]byte("OK"))
	})

	ln, err := net.Listen("tcp", config.LocalLoginAddr)
	if err != nil {
		return fmt.Errorf("could not start the login callback on %s: %w", config.LocalLoginAddr, err)
	}
	srv.Handler = mux
	go func() { _ = srv.Serve(ln) }()
	defer func() {
		c2, cancel := context.WithTimeout(context.Background(), 2*time.Second)
		_ = srv.Shutdown(c2)
		cancel()
	}()

	authURL := fmt.Sprintf("https://anilist.co/api/v2/oauth/authorize?client_id=%s&response_type=token", clientID)
	util.Log("oauth(implicit): opening ", authURL)
	winapi.OpenBrowser(authURL)

	timeout := time.NewTimer(2 * time.Minute)
	defer timeout.Stop()

	var accessToken string
	select {
	case <-ctx.Done():
		return ctx.Err()
	case err := <-errCh:
		return err
	case accessToken = <-tokenCh:
		util.Log("oauth(implicit): got token len=", fmt.Sprint(len(accessToken)))
	case <-timeout.C:
		responseMu.Lock()
		gotResponse := receivedResponse
		responseMu.Unlock()
		if !gotResponse {
			util.Log("oauth(implicit): timeout - user likely closed the browser")
			return errors.New("login cancelled or timed out")
		}
		return errors.New("authentication timeout")
	}

	name, uid, whoErr := whoAmI(ctx, accessToken)
	if whoErr != nil {
		util.Log("oauth: whoAmI error: ", whoErr.Error())
		return fmt.Errorf("failed to verify token: %w", whoErr)
	}

	config.Store.Mu.Lock()
	config.Store.AccessToken = accessToken
	config.Store.Username = name
	config.Store.UserID = uid
	config.Store.ShowAniProfile = true
	config.Store.Mu.Unlock()
	config.Store.Save()

	util.Log("oauth: success; logged in as ", name, " (id ", fmt.Sprint(uid), ")")
	return nil
}

func whoAmI(ctx context.Context, token string) (username string, userID int, err error) {
	var out struct {
		Data struct {
			Viewer struct {
				ID   int    `json:"id"`
				Name string `json:"name"`
			} `json:"Viewer"`
		} `json:"data"`
	}
	if err := GraphQL(ctx, token, "", `query{ Viewer { id name } }`, nil, &out); err != nil {
		return "", 0, fmt.Errorf("whoAmI: %w", err)
	}
	return out.Data.Viewer.Name, out.Data.Viewer.ID, nil
}

type mediaListEntryLite struct {
	ID       int    `json:"id"`
	Status   string `json:"status"`
	Progress int    `json:"progress"`
}

func getMediaListEntry(ctx context.Context, token string, userID int, mediaID int) (*mediaListEntryLite, error) {
	const q = `
query($userId:Int, $mediaId:Int) {
  MediaList(userId:$userId, mediaId:$mediaId, type: ANIME) {
    id
    status
    progress
  }
}`
	var out struct {
		Data struct {
			MediaList *mediaListEntryLite `json:"MediaList"`
		} `json:"data"`
	}
	vars := map[string]any{"userId": userID, "mediaId": mediaID}
	if err := GraphQL(ctx, token, "", q, vars, &out); err != nil {
		return nil, err
	}
	return out.Data.MediaList, nil
}

func saveMediaListEntry(ctx context.Context, token string, mediaID int, progress int, status string) error {
	const m = `
mutation($mediaId:Int, $progress:Int, $status:MediaListStatus) {
  SaveMediaListEntry(mediaId:$mediaId, progress:$progress, status:$status) { id status progress }
}`
	vars := map[string]any{"mediaId": mediaID, "progress": progress, "status": status}
	return GraphQL(ctx, token, "", m, vars, nil)
}

// syncResult describes what a progress sync did to the list entry.
type syncResult struct {
	statusBefore   string
	progressBefore int
	statusAfter    string
}

// StatsInfo turns a sync into a statistics record.
func (r syncResult) StatsInfo(userID, aniID, ep, total int, method string, err error) stats.AniListInfo {
	return stats.AniListInfo{
		UserID: userID, AniID: aniID, Episode: ep, TotalEps: total, Method: method,
		StatusBefore: r.statusBefore, ProgressBefore: r.progressBefore, StatusAfter: r.statusAfter,
		OK: err == nil, Error: record.ErrorClass(err),
	}
}

// SyncProgress updates progress and reports the entry's status
// before and after (from the lookup the sync already does).
func SyncProgress(ctx context.Context, token string, userID int, mediaID int, progress int, totalEps int) (syncResult, error) {
	var res syncResult
	if strings.TrimSpace(token) == "" || userID <= 0 || mediaID <= 0 || progress <= 0 {
		return res, errors.New("invalid sync parameters")
	}
	if totalEps == 1 && progress > 1 {
		progress = 1
	}
	if totalEps > 0 && progress > totalEps {
		progress = totalEps
	}

	var existingStatus string
	if e, err := getMediaListEntry(ctx, token, userID, mediaID); err == nil && e != nil {
		existingStatus = strings.TrimSpace(e.Status)
		res.progressBefore = e.Progress
	}
	res.statusBefore = strings.ToUpper(existingStatus)

	targetStatus := aniStatusCurrent
	switch strings.ToUpper(existingStatus) {
	case aniStatusCompleted:
		targetStatus = aniStatusRepeating
	case aniStatusRepeating:
		targetStatus = aniStatusRepeating
	case aniStatusCurrent:
		targetStatus = aniStatusCurrent
	case "":
		targetStatus = aniStatusCurrent
	default:
		targetStatus = aniStatusCurrent
	}

	if totalEps > 0 && progress >= totalEps {
		targetStatus = aniStatusCompleted
	}

	res.statusAfter = targetStatus
	return res, saveMediaListEntry(ctx, token, mediaID, progress, targetStatus)
}

// RefreshViewer updates the signed-in account's name and ID, and
// calls onChange if they changed.
func RefreshViewer(ctx context.Context, onChange func()) {
	config.Store.Mu.RLock()
	tok := strings.TrimSpace(config.Store.AccessToken)
	config.Store.Mu.RUnlock()
	if tok == "" {
		return
	}
	c, cancel := context.WithTimeout(ctx, 6*time.Second)
	defer cancel()
	name, uid, err := whoAmI(c, tok)
	if err != nil {
		util.Log("viewer refresh failed: ", err.Error())
		return
	}

	config.Store.Mu.Lock()
	changed := config.Store.Username != name || config.Store.UserID != uid
	config.Store.Username = name
	config.Store.UserID = uid
	config.Store.Mu.Unlock()
	if changed {
		config.Store.Save()
		onChange()
	}
}

func TrackingEnabled() bool {
	config.Store.Mu.RLock()
	on := config.Store.AniListTracking
	hasToken := strings.TrimSpace(config.Store.AccessToken) != ""
	uid := config.Store.UserID
	config.Store.Mu.RUnlock()
	return on && hasToken && uid > 0
}
