package wrapped

// wrapped.go runs Koushin Wrapped: the tray item, the background generation
// and the local page.
//
//   - During a year's Wrapped period, Koushin generates that year's Wrapped
//     once in the background (Koushin statistics + AniList), downloads the
//     images it uses and freezes everything, encrypted, next to the
//     statistics. It is never regenerated from live data.
//   - The tray item "Koushin Wrapped <year>" appears only once that's done,
//     and disappears after the period. Everything made for it is deleted
//     then, so it takes no space; the statistics themselves are kept.
//   - If AniList fails, generation retries later (30 min, 2 h, then every
//     6 h and at each start). It never freezes without AniList's data. If
//     only the opening's audio is missing, just that is asked for again,
//     every 10 min (see opening.go).
//   - Clicking the item serves the page on 127.0.0.1 (random port, token)
//     and opens it in the browser with openBrowser.
//
// No timers run for this: the state is checked from the loop Koushin
// already runs, as one time comparison until the next date that matters.

import (
	"context"
	"crypto/subtle"
	"embed"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"mime"
	"net"
	"net/http"
	"os"
	"path"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/getlantern/systray"

	"koushin/internal/stats"
	"koushin/internal/util"
)

//go:embed web/core web/2026
var wrappedWeb embed.FS

// wrappedPresentations maps years to their page folder (web/<dir>).
// A year without its own folder uses the newest one before it.
var wrappedPresentations = map[int]string{2026: "2026"}

func wrappedPresentation(year int) string {
	best, bestYear := "2026", 0
	for y, dir := range wrappedPresentations {
		if y <= year && y > bestYear {
			best, bestYear = dir, y
		}
	}
	return best
}

// wrappedBundle is the frozen file: the data model and its images.
type wrappedBundle struct {
	Doc    json.RawMessage          `json:"doc"`
	Images map[string]*wrappedImage `json:"images"`
	// Audio is the opening of "guess the opening". A frozen Wrapped doesn't
	// hold it: it's a file of its own (see opening.go).
	Audio *wrappedImage `json:"audio,omitempty"`
}

var errWrappedNothing = errors.New("wrapped: nothing to show (no AniList account and no Koushin statistics this year)")

// wrappedRetry is the wait after each failed attempt; the last one repeats.
var wrappedRetry = []time.Duration{5 * time.Minute, 30 * time.Minute, 2 * time.Hour, 6 * time.Hour}

var wrapped struct {
	mu         sync.Mutex
	item, sep  *systray.MenuItem
	shownYear  int
	next       time.Time // nothing changes before this
	generating bool
	retryAt    time.Time
	failures   int
	nothing    map[int]bool // years with nothing to build
	srv        *wrappedServer
}

// AddMenu creates the (hidden) tray item and the line under it.
func AddMenu(ctx context.Context) {
	item := systray.AddMenuItem("Koushin Wrapped", "Your year in anime, with Koushin")
	item.Hide()
	sep := systray.AddSeparatorItem()
	sep.Hide()
	wrapped.mu.Lock()
	wrapped.item, wrapped.sep = item, sep
	wrapped.retryAt = time.Now().Add(time.Minute) // don't compete with startup work
	wrapped.mu.Unlock()
	go func() {
		for range item.ClickedCh {
			wrapped.mu.Lock()
			year := wrapped.shownYear
			wrapped.mu.Unlock()
			if year > 0 {
				wrappedOpen(year)
			}
		}
	}()
	Tick(ctx)
}

// Tick re-evaluates the tray item when something may have changed.
// It's called from the loop Koushin already runs; until the next date that
// matters it costs one time comparison.
func Tick(ctx context.Context) {
	now := time.Now()
	wrapped.mu.Lock()
	defer wrapped.mu.Unlock()
	if wrapped.item == nil || now.Before(wrapped.next) {
		return
	}
	boundary := wrappedNextBoundary(now)
	wrapped.next = boundary
	year, dates, ok := wrappedYearFor(now)
	codec := wrappedCodec()
	keep := 0
	if ok {
		keep = year
	}
	removeOldWrapped(statsDir(), keep)
	switch {
	case !ok || codec == nil || wrapped.nothing[year]:
		wrappedShowLocked(0)
	case stats.WrappedExists(statsDir(), year):
		wrappedShowLocked(year)
	default:
		wrappedShowLocked(0)
		if wrapped.generating {
			return
		}
		if now.Before(wrapped.retryAt) {
			if wrapped.retryAt.Before(boundary) {
				wrapped.next = wrapped.retryAt
			}
			return
		}
		wrapped.generating = true
		go wrappedGenerateAndFreeze(ctx, year, dates, codec)
	}
}

// wrappedFile matches the files made for one year's Wrapped: the frozen
// Wrapped, its opening's audio and state, and half-written ones.
var wrappedFile = regexp.MustCompile(`^wrapped-(\d{4})(-opening)?\.`)

// removeOldWrapped deletes everything made for the Wrapped of every year but
// keep (0 keeps none).
func removeOldWrapped(dir string, keep int) {
	files, _ := filepath.Glob(filepath.Join(dir, "wrapped-*.*"))
	for _, f := range files {
		m := wrappedFile.FindStringSubmatch(filepath.Base(f))
		if m == nil || m[1] == strconv.Itoa(keep) {
			continue
		}
		if err := os.Remove(f); err != nil && !errors.Is(err, os.ErrNotExist) {
			logAppend("wrapped: can't delete ", filepath.Base(f), ": ", err.Error())
		}
	}
}

// wrappedShowLocked shows the item for year (0 hides it).
func wrappedShowLocked(year int) {
	if year == wrapped.shownYear {
		return
	}
	wrapped.shownYear = year
	if year == 0 {
		wrapped.item.Hide()
		wrapped.sep.Hide()
		return
	}
	wrapped.item.SetTitle(fmt.Sprintf("Koushin Wrapped %d", year))
	wrapped.item.Show()
	wrapped.sep.Show()
}

// wrappedCodec returns the statistics codec, or nil when this build has no
// key (development builds can't save a Wrapped).
func wrappedCodec() *stats.Codec {
	c, err := stats.ProductionCodec()
	if err != nil {
		return nil
	}
	return c
}

func wrappedGenerateAndFreeze(ctx context.Context, year int, dates wrappedDates, codec *stats.Codec) {
	start := time.Now()
	n, err := wrappedGenerate(ctx, statsDir(), year, dates, codec)
	wrapped.mu.Lock()
	defer wrapped.mu.Unlock()
	wrapped.generating = false
	wrapped.next = time.Time{} // re-evaluate on the next tick
	switch {
	case err == nil:
		wrapped.failures = 0
		logAppend(fmt.Sprintf("wrapped: %d is ready (%d AniList requests, %s)", year, n, time.Since(start).Round(time.Second)))
		statsFeature("wrapped.generated")
	case errors.Is(err, errWrappedNothing):
		if wrapped.nothing == nil {
			wrapped.nothing = map[int]bool{}
		}
		wrapped.nothing[year] = true
		logAppend("wrapped: ", err.Error())
	default:
		if ctx.Err() != nil {
			return
		}
		wait := wrappedRetry[min(wrapped.failures, len(wrappedRetry)-1)]
		var opening errOpeningWait
		switch {
		case errors.As(err, &opening) && opening.audio:
			wait = openingAudioRetry
			wrapped.failures = 0 // everything else worked
		case errors.As(err, &opening):
			wait = min(wait, openingLookupRetry)
			wrapped.failures++
		default:
			wrapped.failures++
		}
		wrapped.retryAt = time.Now().Add(wait)
		logAppend(fmt.Sprintf("wrapped: generating %d failed (%s); trying again in %s", year, err.Error(), wait))
	}
}

// wrappedGenerate builds year's Wrapped and freezes it in dir. It returns
// how many AniList requests were made.
func wrappedGenerate(ctx context.Context, dir string, year int, dates wrappedDates, codec *stats.Codec) (int, error) {
	now := time.Now()
	ky, err := wrappedKoushinYear(year, dates, codec)
	if err != nil {
		return 0, err
	}
	token, uid := app.Account()
	ua := app.UserAgent()
	if err := retryOpeningAudio(ctx, dir, year, now, ua); err != nil {
		return 0, fmt.Errorf("opening: %w", err)
	}
	p := newALPacer(ua)
	in := wrappedInputs{Year: year, Dates: dates, Now: now, Koushin: ky}
	if token != "" && uid > 0 {
		in.AniList, err = fetchWrappedAniList(ctx, p, token, uid, "", year, dates, now.Location())
		if err != nil {
			return p.count, err
		}
	} else if ky.Sessions == 0 {
		return 0, errWrappedNothing
	}
	if err := fetchWrappedExtras(ctx, p, token, &in); err != nil {
		return p.count, err
	}
	if err := prepareWrappedOpening(ctx, dir, &in, ua); err != nil {
		return p.count, fmt.Errorf("opening: %w", err)
	}
	bundle, err := wrappedAssemble(ctx, in, ua)
	if err != nil {
		return p.count, err
	}
	data, err := json.Marshal(bundle)
	if err != nil {
		return p.count, err
	}
	return p.count, stats.SaveWrapped(dir, codec, year, data)
}

// wrappedKoushinYear reads the statistics history and computes the year.
func wrappedKoushinYear(year int, dates wrappedDates, codec *stats.Codec) (*stats.KoushinYear, error) {
	var events []stats.Event
	collect := func(e stats.Event) { events = append(events, e) }
	from, to := time.Unix(0, 0), dates.Cutoff.at(time.UTC).AddDate(0, 0, 2)
	var err error
	if db := app.StatsDB(); db != nil {
		err = db.Events(from, to, collect)
	} else if codec != nil {
		err = stats.ReadEvents(statsDir(), codec, from, to, collect)
	}
	if err != nil {
		return nil, fmt.Errorf("reading statistics: %w", err)
	}
	return stats.BuildKoushinYear(events, dates.window(year)), nil
}

// fetchWrappedAniList gets the user's list, activities and the account.
// devUser (development only) reads a public list without a token.
func fetchWrappedAniList(ctx context.Context, p *alPacer, token string, uid int, devUser string, year int, dates wrappedDates, loc *time.Location) (*alData, error) {
	al := &alData{}
	var err error
	if al.Viewer, err = p.fetchViewer(ctx, token, devUser); err != nil {
		return nil, fmt.Errorf("account: %w", err)
	}
	if devUser != "" {
		uid = al.Viewer.ID
	}
	if al.Anime, err = p.fetchCollection(ctx, token, uid, "ANIME"); err != nil {
		return nil, fmt.Errorf("anime list: %w", err)
	}
	if al.Manga, err = p.fetchCollection(ctx, token, uid, "MANGA"); err != nil {
		return nil, fmt.Errorf("manga list: %w", err)
	}
	from := time.Date(year, 1, 1, 0, 0, 0, 0, loc).Add(-14 * time.Hour).Unix() // zones: filtered exactly later
	to := dates.Cutoff.at(loc).Add(14 * time.Hour).Unix()
	if al.Activities, err = p.fetchActivities(ctx, token, uid, from, to); err != nil {
		return nil, fmt.Errorf("activities: %w", err)
	}
	return al, nil
}

// fetchWrappedExtras gets credits (voice actors, theme performers) and the
// titles/covers of shows Koushin saw that aren't on the list.
func fetchWrappedExtras(ctx context.Context, p *alPacer, token string, in *wrappedInputs) error {
	if in.AniList != nil {
		ids := wrappedCreditIDs(*in)
		credits, err := p.fetchCredits(ctx, token, ids)
		if err != nil {
			return fmt.Errorf("credits: %w", err)
		}
		in.AniList.Credits = credits
		// Tags, list statistics and airing times are extras: if AniList
		// refuses one of these queries, its pages are skipped.
		var refused errAniListGraphQL
		in.AniList.Details, err = p.fetchDetails(ctx, ids)
		if errors.As(err, &refused) {
			logAppend("wrapped: details: ", err.Error())
		} else if err != nil {
			return fmt.Errorf("details: %w", err)
		}
		in.AniList.Airing, err = p.fetchAiring(ctx, wrappedAiringIDs(*in, ids),
			time.Date(in.Year, 1, 1, 0, 0, 0, 0, time.UTC).AddDate(0, 0, -8).Unix(), in.Dates.Cutoff.at(time.UTC).AddDate(0, 0, 1).Unix())
		if errors.As(err, &refused) {
			logAppend("wrapped: airing times: ", err.Error())
		} else if err != nil {
			return fmt.Errorf("airing times: %w", err)
		}
	}
	onList := map[int]bool{}
	if in.AniList != nil {
		for _, e := range in.AniList.Anime {
			onList[e.Media.ID] = true
		}
	}
	var ids []int
	seen := map[int]bool{}
	want := func(id int) {
		if id > 0 && !onList[id] && !seen[id] && len(ids) < 100 {
			seen[id] = true
			ids = append(ids, id)
		}
	}
	if in.Koushin != nil {
		for _, a := range in.Koushin.Anime {
			want(a.AniID)
		}
		for _, t := range in.Koushin.Themes {
			want(t.AniID)
		}
	}
	if len(ids) == 0 {
		return nil
	}
	pub, err := p.fetchPublicMedia(ctx, ids)
	if err != nil {
		return fmt.Errorf("titles: %w", err)
	}
	in.Public = pub
	return nil
}

// wrappedAssemble builds the data model and downloads its images. An image
// that doesn't exist is left out (the page draws a placeholder); any other
// failure fails the whole attempt, so a Wrapped is only frozen complete.
func wrappedAssemble(ctx context.Context, in wrappedInputs, ua string) (*wrappedBundle, error) {
	doc, refs := buildWrapped(in)
	data, err := json.Marshal(doc)
	if err != nil {
		return nil, err
	}
	b := &wrappedBundle{Doc: data, Images: map[string]*wrappedImage{}}
	for _, r := range refs {
		img, err := downloadImage(ctx, r.URL, ua)
		for try := 0; try < 3 && err != nil && !errors.Is(err, errImageMissing) && ctx.Err() == nil; try++ {
			if err := sleepErr(ctx, alRetry[try]); err != nil {
				return nil, err
			}
			img, err = downloadImage(ctx, r.URL, ua)
		}
		if errors.Is(err, errImageMissing) {
			continue
		}
		if err != nil {
			return nil, fmt.Errorf("images: %w", err)
		}
		b.Images[r.Key] = img
	}
	return b, nil
}

// ---------------------------------------------------------------------------
// The local page
// ---------------------------------------------------------------------------

type wrappedServer struct {
	year  int
	url   string
	srv   *http.Server
	timer *time.Timer

	mu   sync.Mutex
	page string // the newest page load (X-Koushin-Page): only its "closed" counts
}

// wrappedIdle is how long the page server stays up after the last request,
// in case the page couldn't say it was closed (a crash, a killed browser).
const wrappedIdle = 30 * time.Minute

// wrappedClosedGrace is how long the page server stays up after the page
// says it was closed: long enough for a reload to reconnect.
var wrappedClosedGrace = 10 * time.Second

// wrappedOpen opens year's frozen Wrapped in the browser.
func wrappedOpen(year int) {
	wrapped.mu.Lock()
	if s := wrapped.srv; s != nil && s.year == year {
		u := s.url
		s.timer.Reset(wrappedIdle)
		wrapped.mu.Unlock()
		openBrowser(u)
		return
	}
	wrapped.mu.Unlock()

	codec := wrappedCodec()
	plain, err := stats.LoadWrapped(statsDir(), codec, year)
	if err != nil {
		logAppend("wrapped: can't open ", strconv.Itoa(year), ": ", err.Error())
		messageBox("Koushin Wrapped", "Your Wrapped couldn't be opened.\n\n"+err.Error(), mbOK|mbIconError)
		return
	}
	var b wrappedBundle
	if err := json.Unmarshal(plain, &b); err != nil {
		logAppend("wrapped: can't read ", strconv.Itoa(year), ": ", err.Error())
		return
	}
	b.Audio = loadOpeningAudio(statsDir(), year)
	s, err := wrappedServe(year, &b, func() {
		wrapped.mu.Lock()
		if wrapped.srv != nil && wrapped.srv.year == year {
			wrapped.srv = nil
		}
		wrapped.mu.Unlock()
	})
	if err != nil {
		logAppend("wrapped: page: ", err.Error())
		return
	}
	wrapped.mu.Lock()
	old := wrapped.srv
	wrapped.srv = s
	wrapped.mu.Unlock()
	if old != nil {
		_ = old.srv.Close()
	}
	statsFeature("wrapped.open")
	openBrowser(s.url)
}

// wrappedEvents are the page events recorded as local "feature" statistics.
var wrappedEvents = map[string]bool{"start": true, "finished": true, "save": true, "save-square": true, "save-gif": true, "replay": true}

// wrappedServe starts the page server for a bundle. It stops by itself
// shortly after the page is closed, or after wrappedIdle without requests
// (then calls onStop).
func wrappedServe(year int, b *wrappedBundle, onStop func()) (*wrappedServer, error) {
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		return nil, err
	}
	token := util.RandBase64URL(18)
	authorized := func(r *http.Request) bool {
		return subtle.ConstantTimeCompare([]byte(r.Header.Get("X-Koushin-Token")), []byte(token)) == 1
	}
	site, err := fs.Sub(wrappedWeb, "web")
	if err != nil {
		ln.Close()
		return nil, err
	}
	pres := wrappedPresentation(year)
	s := &wrappedServer{year: year}
	s.timer = time.AfterFunc(wrappedIdle, func() {
		_ = s.srv.Close()
		if onStop != nil {
			onStop()
		}
	})
	headers := func(w http.ResponseWriter) {
		s.timer.Reset(wrappedIdle)
		h := w.Header()
		h.Set("Cache-Control", "no-store")
		h.Set("X-Content-Type-Options", "nosniff")
		h.Set("Referrer-Policy", "no-referrer")
		h.Set("Content-Security-Policy", "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; "+
			"img-src 'self' blob: data:; media-src blob:; connect-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'")
	}
	serveFile := func(w http.ResponseWriter, name string) {
		data, err := fs.ReadFile(site, name)
		if err != nil {
			http.NotFound(w, nil)
			return
		}
		typ := mime.TypeByExtension(path.Ext(name))
		if typ == "" {
			typ = "application/octet-stream"
		}
		w.Header().Set("Content-Type", typ)
		_, _ = w.Write(data)
	}

	mux := http.NewServeMux()
	mux.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
		headers(w)
		if r.URL.Path != "/" {
			http.NotFound(w, r)
			return
		}
		serveFile(w, pres+"/index.html")
	})
	mux.HandleFunc("/assets/", func(w http.ResponseWriter, r *http.Request) {
		headers(w)
		name := strings.TrimPrefix(path.Clean(r.URL.Path), "/assets/")
		dir, _, _ := strings.Cut(name, "/")
		if dir != "core" && dir != pres {
			http.NotFound(w, r)
			return
		}
		serveFile(w, name)
	})
	mux.HandleFunc("/api/data", func(w http.ResponseWriter, r *http.Request) {
		headers(w)
		if !authorized(r) {
			util.WriteJSON(w, http.StatusForbidden, map[string]any{"error": "forbidden"})
			return
		}
		s.mu.Lock()
		s.page = r.Header.Get("X-Koushin-Page")
		s.mu.Unlock()
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write(b.Doc)
	})
	mux.HandleFunc("/api/img/", func(w http.ResponseWriter, r *http.Request) {
		headers(w)
		if !authorized(r) {
			w.WriteHeader(http.StatusForbidden)
			return
		}
		img := b.Images[strings.TrimPrefix(r.URL.Path, "/api/img/")]
		if img == nil {
			http.NotFound(w, r)
			return
		}
		w.Header().Set("Content-Type", img.Type)
		_, _ = w.Write(img.Data)
	})
	mux.HandleFunc("/api/opening", func(w http.ResponseWriter, r *http.Request) {
		headers(w)
		if !authorized(r) {
			w.WriteHeader(http.StatusForbidden)
			return
		}
		if b.Audio == nil {
			http.NotFound(w, r)
			return
		}
		w.Header().Set("Content-Type", b.Audio.Type)
		_, _ = w.Write(b.Audio.Data)
	})
	mux.HandleFunc("/api/event", func(w http.ResponseWriter, r *http.Request) {
		headers(w)
		// The "closed" event comes from navigator.sendBeacon, which can't
		// set headers: it carries the token and page in its body instead.
		var body struct {
			Name  string `json:"name"`
			Token string `json:"t"`
			Page  string `json:"page"`
		}
		ok := r.Method == http.MethodPost && json.NewDecoder(http.MaxBytesReader(w, r.Body, 1024)).Decode(&body) == nil
		page := r.Header.Get("X-Koushin-Page")
		if body.Token != "" {
			r.Header.Set("X-Koushin-Token", body.Token)
			page = body.Page
		}
		if !ok || !authorized(r) {
			w.WriteHeader(http.StatusForbidden)
			return
		}
		switch {
		case body.Name == "closed":
			// The tab was closed or left: stop soon, unless it reloads.
			// A reload's new page may load before the old page's "closed"
			// arrives: only the newest page can close.
			s.mu.Lock()
			newest := s.page == page
			s.mu.Unlock()
			if newest {
				s.timer.Reset(wrappedClosedGrace)
			}
		case wrappedEvents[body.Name]:
			statsFeature("wrapped." + body.Name)
		}
		w.WriteHeader(http.StatusNoContent)
	})

	s.srv = &http.Server{Handler: mux, ReadHeaderTimeout: 5 * time.Second}
	s.url = fmt.Sprintf("http://%s/#t=%s", ln.Addr().String(), token)
	go func() { _ = s.srv.Serve(ln) }()
	return s, nil
}

// ---------------------------------------------------------------------------
// Development and troubleshooting flags
// ---------------------------------------------------------------------------

// Flags handles Wrapped's command-line flags and removes them (and
// their values) from args. It returns true when Koushin should exit after.
//
//	--wrapped-preview <fixture|file.json|@anilist-user>  (development builds)
//	--wrapped-regenerate <year>  (test builds) delete a frozen Wrapped so it's
//	                             made again (run it while Koushin is closed)
//	--wrapped-test, --wrapped-test-delete  (test builds) see trial.go
//
// Releases ignore the test build flags.
func Flags(args []string) (rest []string, exit bool) {
	for i := 0; i < len(args); i++ {
		a := args[i]
		val := ""
		if i+1 < len(args) {
			val = args[i+1]
		}
		switch a {
		case "--wrapped-preview":
			i++
			wrappedPreview(val)
			exit = true
		case "--wrapped-regenerate":
			i++
			if y, err := strconv.Atoi(val); err == nil && wrappedTestBuild {
				if err := stats.RemoveWrapped(statsDir(), y); err != nil {
					logAppend("wrapped: regenerate: ", err.Error())
				} else {
					logAppend("wrapped: removed ", val, "; it will be generated again")
				}
			}
		default:
			if wrappedTestFlag(a) {
				exit = true
				continue
			}
			rest = append(rest, a)
		}
	}
	return rest, exit
}

// wrappedPreview opens Wrapped with preview data and waits until the page
// has been idle for a while. Development builds only (see
// preview_dev.go).
func wrappedPreview(name string) {
	b, err := wrappedPreviewBundle(name)
	if err != nil {
		logAppend("wrapped preview: ", err.Error())
		messageBox("Koushin Wrapped preview", err.Error(), mbOK|mbIconError)
		return
	}
	year := 2026
	var head struct {
		Year int `json:"year"`
	}
	if json.Unmarshal(b.Doc, &head) == nil && head.Year > 0 {
		year = head.Year
	}
	done := make(chan struct{})
	s, err := wrappedServe(year, b, func() { close(done) })
	if err != nil {
		logAppend("wrapped preview: ", err.Error())
		return
	}
	if os.Getenv("KOUSHIN_WRAPPED_NO_BROWSER") == "" {
		openBrowser(s.url)
	}
	if f := os.Getenv("KOUSHIN_WRAPPED_URL_FILE"); f != "" {
		_ = os.WriteFile(f, []byte(s.url), 0o600)
	}
	<-done
}
