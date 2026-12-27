package wrapped

// opening.go is the music of "guess the opening": it picks an
// opening from the year's shows on AnimeThemes, and keeps its audio on this
// computer for as long as Wrapped can be opened.
//
//   - The audio is downloaded while Wrapped is made, so the page never waits
//     for AnimeThemes. It's a separate file next to the frozen Wrapped, and
//     is deleted with it when the Wrapped period is over.
//   - If AnimeThemes can't be reached, making Wrapped is tried again (like
//     any other failure) for a day. After that Wrapped opens without the
//     sound and the page shows the song's title instead. While it waits for
//     a known audio file, only that file is asked for every few minutes: the
//     rest of Wrapped (AniList) is fetched again once it's here.
//
// Only AniList IDs are sent, and the audio file is requested by its address.

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"
	"unicode/utf8"

	"koushin/internal/anime"
	"koushin/internal/stats"
)

// wrappedOpening is the opening chosen for the game.
type wrappedOpening struct {
	AniID  int
	Slug   string
	Song   string
	Artist string
	Audio  string // address of its audio on AnimeThemes, or ""
}

// wrappedOpeningWait is how long Wrapped waits for the audio before it opens
// without it (0 in test builds' --wrapped-test).
var wrappedOpeningWait = 24 * time.Hour

const (
	// openingAudioRetry is the wait before the audio is asked for again: one
	// small request.
	openingAudioRetry = 10 * time.Minute
	// openingLookupRetry is the longest wait when the shows couldn't be looked
	// up, so there's no audio to ask for yet. GetThemes itself waits up to 2 h.
	openingLookupRetry = 2 * time.Hour
)

// errOpeningWait is a failed attempt that only lacks the opening.
type errOpeningWait struct {
	error
	audio bool // the audio's address is known
}

func (e errOpeningWait) Unwrap() error { return e.error }

const (
	openingLookups  = 8        // shows looked up at most
	openingMaxAudio = 16 << 20 // openings are 2-4 MB
)

// openingState remembers, across restarts, since when the audio is awaited
// and which audio is already here.
type openingState struct {
	Since time.Time `json:"since"`
	URL   string    `json:"url,omitempty"` // the downloaded audio's address
	// Want is the audio that couldn't be downloaded yet.
	Want string `json:"want,omitempty"`
}

func openingStatePath(dir string, year int) string {
	return filepath.Join(dir, fmt.Sprintf("wrapped-%d-opening.json", year))
}

func openingAudioPath(dir string, year int) string {
	return filepath.Join(dir, fmt.Sprintf("wrapped-%d-opening.ogg", year))
}

func loadOpeningState(dir string, year int) openingState {
	var s openingState
	if b, err := os.ReadFile(openingStatePath(dir, year)); err == nil {
		_ = json.Unmarshal(b, &s)
	}
	return s
}

func saveOpeningState(dir string, year int, s openingState) error {
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	b, err := json.Marshal(s)
	if err != nil {
		return err
	}
	return writeFileViaTemp(openingStatePath(dir, year), b)
}

func writeFileViaTemp(path string, b []byte) error {
	tmp := path + ".tmp"
	if err := os.WriteFile(tmp, b, 0o600); err != nil {
		return err
	}
	return os.Rename(tmp, path)
}

// loadOpeningAudio returns the saved audio of year's opening, or nil.
func loadOpeningAudio(dir string, year int) *wrappedImage {
	b, err := os.ReadFile(openingAudioPath(dir, year))
	if err != nil || !isOgg(b) {
		return nil
	}
	return &wrappedImage{Type: "audio/ogg", Data: b}
}

func isOgg(b []byte) bool { return bytes.HasPrefix(b, []byte("OggS")) }

// retryOpeningAudio asks again for the audio that an earlier attempt couldn't
// get. An error means it's still not there: the rest can wait.
func retryOpeningAudio(ctx context.Context, dir string, year int, now time.Time, ua string) error {
	st := loadOpeningState(dir, year)
	if st.Want == "" || st.Since.After(now) || now.Sub(st.Since) >= wrappedOpeningWait {
		return nil
	}
	if err := st.download(ctx, dir, year, st.Want, ua); err != nil {
		return errOpeningWait{err, true}
	}
	return saveOpeningState(dir, year, st)
}

// download gets the audio and saves it. Audio that will never be there is
// not an error.
func (st *openingState) download(ctx context.Context, dir string, year int, url, ua string) error {
	st.Want = url
	audio, err := downloadOpening(ctx, url, ua)
	if errors.Is(err, errAudioMissing) {
		st.Want = "" // use the title
		return nil
	}
	if err != nil {
		return err
	}
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	if err := writeFileViaTemp(openingAudioPath(dir, year), audio); err != nil {
		return err
	}
	st.URL, st.Want = url, ""
	return nil
}

// prepareWrappedOpening picks the opening and gets its audio. It returns an
// error only while it's worth trying again later.
func prepareWrappedOpening(ctx context.Context, dir string, in *wrappedInputs, ua string) error {
	st := loadOpeningState(dir, in.Year)
	if st.Since.IsZero() || st.Since.After(in.Now) {
		st.Since = in.Now
	}
	op, err := pickOpening(ctx, in, ua)
	if err == nil && op != nil && op.Audio != "" {
		have := st.URL == op.Audio && loadOpeningAudio(dir, in.Year) != nil
		if !have {
			err = st.download(ctx, dir, in.Year, op.Audio, ua)
		} else {
			st.Want = ""
		}
	}
	in.Opening = op
	if serr := saveOpeningState(dir, in.Year, st); serr != nil && err == nil {
		err = serr
	}
	if err != nil && ctx.Err() == nil && in.Now.Sub(st.Since) >= wrappedOpeningWait {
		logAppend("wrapped: opening without its audio: ", err.Error())
		return nil
	}
	if err != nil {
		return errOpeningWait{err, st.Want != ""}
	}
	return nil
}

// openingShow is a show that can be in the game.
type openingShow struct {
	aniID  int
	titles []string
	theme  *stats.ThemeCount // the opening Koushin heard, if any
}

// openingShows lists the year's shows for the game: the ones whose opening
// Koushin heard first, then the most watched.
func openingShows(in *wrappedInputs) []openingShow {
	b := &wrappedBuilder{in: *in, loc: in.Now.Location(), win: in.Dates.window(in.Year), doc: &wrappedDoc{Media: map[string]*wMedia{}}, images: map[string]string{}}
	byID := map[int]*alMedia{}
	hidden := map[int]bool{}
	for id, m := range in.Public {
		byID[id] = m
	}
	if al := in.AniList; al != nil {
		b.adult = al.Viewer.Options.DisplayAdultContent
		for i := range al.Anime {
			byID[al.Anime[i].Media.ID] = &al.Anime[i].Media
			hidden[al.Anime[i].Media.ID] = al.Anime[i].Private
		}
	}
	var list []openingShow
	seen := map[int]bool{}
	add := func(id int, title string, th *stats.ThemeCount) {
		m := byID[id]
		if id <= 0 || seen[id] || hidden[id] || m == nil || m.IsAdult || m.Format == "MOVIE" || m.Format == "MUSIC" {
			return
		}
		seen[id] = true
		list = append(list, openingShow{id, []string{title, m.Title.English, m.Title.Romaji, m.Title.Native}, th})
	}
	if ky := in.Koushin; ky != nil {
		for i := range ky.Themes {
			if t := &ky.Themes[i]; t.Theme.Type == "OP" && t.Theme.Song != "" && t.Episodes >= 3 {
				add(t.AniID, t.Title, t)
			}
		}
	}
	if in.AniList != nil {
		for _, y := range b.ranked(b.yearEntries(in.AniList.Anime, "a", b.activitiesByMedia())) {
			add(y.e.Media.ID, "", nil)
		}
	}
	if in.Koushin != nil {
		for _, a := range in.Koushin.Anime {
			add(a.AniID, a.Title, nil)
		}
	}
	return list
}

// pickOpening finds an opening of the year's shows with audio, or without
// if none has any. nil means there's nothing to play the game with.
func pickOpening(ctx context.Context, in *wrappedInputs, ua string) (*wrappedOpening, error) {
	shows := openingShows(in)
	if len(shows) < 4 {
		return nil, nil
	}
	var silent *wrappedOpening
	var failed error
	for _, s := range shows[:min(openingLookups, len(shows))] {
		themes, err := app.Themes(ctx, s.aniID, ua)
		if err != nil {
			failed = err
			if ctx.Err() != nil {
				return nil, err
			}
		}
		op := openingOf(s, themes)
		if op == nil {
			continue
		}
		if op.Audio != "" {
			return op, nil
		}
		if silent == nil {
			silent = op
		}
	}
	return silent, failed
}

// openingOf picks a show's opening for the game, or nil when it has none
// whose title and artist keep the answer secret.
func openingOf(s openingShow, themes []Theme) *wrappedOpening {
	var res *wrappedOpening
	if t := s.theme; t != nil && !givesAway(s.titles, t.Theme.Song, t.Theme.Artist) {
		res = &wrappedOpening{AniID: s.aniID, Slug: t.Theme.Slug, Song: t.Theme.Song, Artist: t.Theme.Artist}
	}
	for _, t := range themes {
		if t.Type != "OP" || t.Group || t.Song == "" || givesAway(s.titles, t.Song, t.Artist) {
			continue
		}
		if s.theme != nil && t.ID != s.theme.Theme.ID {
			continue
		}
		op := &wrappedOpening{AniID: s.aniID, Slug: t.Slug, Song: t.Song, Artist: t.Artist, Audio: t.Audio}
		if op.Audio != "" {
			return op
		}
		if res == nil {
			res = op
		}
	}
	return res
}

// givesAway reports whether a song's title or artist names the show.
func givesAway(titles []string, song, artist string) bool {
	for _, t := range titles {
		n := normName(t)
		if n == "" {
			continue
		}
		for _, s := range []string{normName(song), normName(artist)} {
			if s == "" {
				continue
			}
			if s == n || utf8.RuneCountInString(n) >= 4 && strings.Contains(s, n) || utf8.RuneCountInString(s) >= 4 && strings.Contains(n, s) {
				return true
			}
		}
	}
	return false
}

var errAudioMissing = errors.New("audio not found")

var openingClient = &http.Client{
	Timeout: 3 * time.Minute,
	CheckRedirect: func(r *http.Request, via []*http.Request) error {
		if len(via) >= 5 || !anime.AllowedAudioHost(r.URL.String()) {
			return errors.New("unexpected redirect")
		}
		return nil
	},
}

// downloadOpening gets an opening's audio.
func downloadOpening(ctx context.Context, raw, ua string) ([]byte, error) {
	if !anime.AllowedAudioHost(raw) {
		return nil, errAudioMissing
	}
	req, err := http.NewRequestWithContext(ctx, "GET", raw, nil)
	if err != nil {
		return nil, err
	}
	if ua != "" {
		req.Header.Set("User-Agent", ua)
	}
	resp, err := openingClient.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	switch {
	case resp.StatusCode == http.StatusNotFound || resp.StatusCode == http.StatusGone:
		return nil, errAudioMissing
	case resp.StatusCode != http.StatusOK:
		return nil, fmt.Errorf("audio http %d", resp.StatusCode)
	}
	b, err := io.ReadAll(io.LimitReader(resp.Body, openingMaxAudio+1))
	if err != nil {
		return nil, err
	}
	if len(b) > openingMaxAudio || !isOgg(b) {
		return nil, errAudioMissing
	}
	return b, nil
}

// guessOpening adds the game: the chosen opening's show and three others.
func (b *wrappedBuilder) guessOpening(anime []*yearEntry) {
	op := b.in.Opening
	if op == nil {
		return
	}
	shows := openingShows(&b.in)
	var answer openingShow
	for _, s := range shows {
		if s.aniID == op.AniID {
			answer = s
		}
	}
	if answer.aniID == 0 {
		return
	}
	med := func(id int) *alMedia {
		if b.in.AniList != nil {
			for i := range b.in.AniList.Anime {
				if b.in.AniList.Anime[i].Media.ID == id {
					return &b.in.AniList.Anime[i].Media
				}
			}
		}
		return b.in.Public[id]
	}
	ids := []int{answer.aniID}
	for _, s := range shows {
		if len(ids) == 4 {
			break
		}
		ok := s.aniID != answer.aniID && !givesAway(s.titles, op.Song, op.Artist)
		for _, id := range ids { // two seasons of one show would be unfair
			ok = ok && !sameFranchise(med(id), med(s.aniID))
		}
		if ok {
			ids = append(ids, s.aniID)
		}
	}
	if len(ids) < 4 {
		return
	}
	g := &wGuessOP{Slug: op.Slug, Song: op.Song, Artist: op.Artist}
	for _, id := range ids {
		g.Options = append(g.Options, b.koushinMedia(stats.YearAnime{AniID: id}))
	}
	g.Answer = g.Options[0]
	if k := b.doc.Koushin; k != nil && k.Theme != nil {
		g.OfYear = k.Theme.Media == g.Answer && k.Theme.Song == g.Song
	}
	r := (b.in.Year + op.AniID) % 4
	g.Options[0], g.Options[r] = g.Options[r], g.Options[0]
	b.doc.Games.GuessOpening = g
}
