package stats

// wrapped.go holds the statistics side of Koushin Wrapped: the encrypted file
// a finished Wrapped is frozen in, and Koushin's own numbers for one year's
// window.
//
// A Wrapped covers 1 January 00:00 up to its cutoff date 00:00 (exclusive),
// in local time. Each event is judged in the time zone it was recorded in, so
// a trip abroad can't move an event across the cutoff.

import (
	"bytes"
	"compress/gzip"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"sort"
	"time"
)

// kindWrapped is the container kind of a frozen Wrapped: one gzip'd document.
const kindWrapped byte = 4

// maxWrappedSize bounds a decompressed Wrapped (data model + images).
const maxWrappedSize = 64 << 20

func wrappedPath(dir string, year int) string {
	return filepath.Join(dir, fmt.Sprintf("wrapped-%d.dat", year))
}

// SaveWrapped freezes a year's Wrapped: plain is gzip'd, encrypted and
// written atomically next to the statistics.
func SaveWrapped(dir string, c *Codec, year int, plain []byte) error {
	if c == nil {
		return ErrNoKey
	}
	var buf bytes.Buffer
	zw := gzip.NewWriter(&buf)
	if _, err := zw.Write(plain); err != nil {
		return err
	}
	if err := zw.Close(); err != nil {
		return err
	}
	sealed, err := c.Seal(kindWrapped, buf.Bytes())
	if err != nil {
		return err
	}
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	return writeFileAtomic(wrappedPath(dir, year), sealed)
}

// LoadWrapped reads a frozen Wrapped. It returns an error wrapping
// os.ErrNotExist when that year has none.
func LoadWrapped(dir string, c *Codec, year int) ([]byte, error) {
	if c == nil {
		return nil, ErrNoKey
	}
	data, err := os.ReadFile(wrappedPath(dir, year))
	if err != nil {
		return nil, err
	}
	z, err := c.Open(kindWrapped, data)
	if err != nil {
		return nil, err
	}
	zr, err := gzip.NewReader(bytes.NewReader(z))
	if err != nil {
		return nil, fmt.Errorf("%w: %v", ErrFormat, err)
	}
	plain, err := io.ReadAll(io.LimitReader(zr, maxWrappedSize+1))
	if err != nil {
		return nil, fmt.Errorf("%w: %v", ErrFormat, err)
	}
	if len(plain) > maxWrappedSize {
		return nil, fmt.Errorf("%w: too large", ErrFormat)
	}
	return plain, nil
}

// WrappedExists reports whether a frozen Wrapped file exists for year.
func WrappedExists(dir string, year int) bool {
	_, err := os.Stat(wrappedPath(dir, year))
	return err == nil
}

// RemoveWrapped deletes a year's frozen Wrapped (development "regenerate").
func RemoveWrapped(dir string, year int) error {
	err := os.Remove(wrappedPath(dir, year))
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	return err
}

// ---------------------------------------------------------------------------
// The year window
// ---------------------------------------------------------------------------

// YearWindow is the part of a year a Wrapped covers: 1 January 00:00 up to
// the cutoff date 00:00 (exclusive), in local time.
type YearWindow struct {
	Year        int
	CutoffYear  int
	CutoffMonth time.Month
	CutoffDay   int
}

// bounds returns the window's start and end in the given zone.
func (w YearWindow) bounds(loc *time.Location) (time.Time, time.Time) {
	return time.Date(w.Year, 1, 1, 0, 0, 0, 0, loc),
		time.Date(w.CutoffYear, w.CutoffMonth, w.CutoffDay, 0, 0, 0, 0, loc)
}

// Contains reports whether t, read in its own zone, is inside the window.
func (w YearWindow) Contains(t time.Time) bool {
	from, to := w.bounds(t.Location())
	return !t.Before(from) && t.Before(to)
}

// Before reports whether t, read in its own zone, is before the window.
func (w YearWindow) Before(t time.Time) bool {
	from, _ := w.bounds(t.Location())
	return t.Before(from)
}

// ContainsEvent reports whether an event falls in the window, judged in the
// time zone it was recorded in.
func (w YearWindow) ContainsEvent(e *Event) bool { return w.Contains(e.Time()) }

// ---------------------------------------------------------------------------
// Koushin's numbers for one year
// ---------------------------------------------------------------------------

// KoushinYear is what Koushin itself saw during a year's window.
type KoushinYear struct {
	// FirstEvent is the time of the first statistics event ever recorded
	// (unix ms, 0 if none), with its zone offset in minutes. It answers
	// "Koushin started tracking on…".
	FirstEvent   int64 `json:"firstEvent"`
	FirstEventTZ int   `json:"firstEventTZ"`

	PlaySec   float64 `json:"play"`
	Sessions  int     `json:"sessions"`  // viewings (glimpses excluded)
	Completed int     `json:"completed"` // completed episode viewings
	Rewatched int     `json:"rewatched"` // completions of an episode completed before
	PausedSec float64 `json:"paused"`

	Days     map[string]float64 `json:"days"`     // local date -> seconds played
	Hours    [24]float64        `json:"hours"`    // local hour -> seconds played
	Weekdays [7]float64         `json:"weekdays"` // Sunday=0 -> seconds played

	Anime []YearAnime `json:"anime"` // most played first

	LongestSitting YearSitting `json:"longestSitting"`
	Marathons      int         `json:"marathons"`

	// Themes counts the openings/endings of the window's episodes (0.3.5+).
	Themes        []ThemeCount `json:"themes,omitempty"`
	ThemeReliable int          `json:"themeReliable"`
	ThemeTotal    int          `json:"themeTotal"`

	People []YearPerson `json:"people,omitempty"` // watch party companions, most time first

	Launches   int     `json:"launches"`
	Crashes    int     `json:"crashes"` // runs that ended without a clean shutdown
	AppSec     float64 `json:"appSec"`
	Chapters   int     `json:"chapters"`
	MangaSec   float64 `json:"mangaSec"`
	Parties    int     `json:"parties"`
	PartySec   float64 `json:"partySec"`
	SpeedUpSec float64 `json:"speedUpSec"` // media time gained by watching faster than 1x

	Habits YearHabits `json:"habits"` // see wrapped_habits.go
}

// YearAnime is one show's numbers in the window.
type YearAnime struct {
	Key       string  `json:"key"` // AnimeKey
	AniID     int     `json:"ani,omitempty"`
	Title     string  `json:"title"`
	PlaySec   float64 `json:"play"`
	Sessions  int     `json:"sessions"`
	Completed int     `json:"completed"`
	UniqueEps int     `json:"uniqueEps"` // distinct episodes completed in the window
}

// YearSitting is one run of sessions with gaps under SittingGap.
type YearSitting struct {
	Start     int64   `json:"start,omitempty"` // unix ms
	TZ        int     `json:"tz,omitempty"`
	Sec       float64 `json:"sec,omitempty"`
	Completed int     `json:"completed,omitempty"`
}

// YearPerson is time spent with one watch party companion in the window.
type YearPerson struct {
	ID        int     `json:"id"`
	Name      string  `json:"name"`
	PlaySec   float64 `json:"play"`
	Completed int     `json:"completed"`
}

// BuildKoushinYear computes Koushin's numbers for a window from the full
// event history (sorted, as ReadEvents returns it). Events before the window
// are only used as history: which episodes were already completed.
func BuildKoushinYear(events []Event, w YearWindow) *KoushinYear {
	ky := &KoushinYear{Days: map[string]float64{}}
	completedBefore := map[string]bool{} // episode key -> completed before the window
	completedInWin := map[string]bool{}  // episode key -> completed in the window
	anime := map[string]*YearAnime{}
	people := map[int]*YearPerson{}
	var sessions []*WatchSession
	var sit YearSitting
	var sitLastEnd int64
	sitMarathon := false
	habits := newYearHabits()

	for i := range events {
		e := &events[i]
		if ky.FirstEvent == 0 || e.T < ky.FirstEvent {
			ky.FirstEvent, ky.FirstEventTZ = e.T, e.TZ
		}
		in := w.ContainsEvent(e)
		if !in {
			if e.Kind == KindWatch && e.Watch != nil && e.Watch.Completed && w.Before(e.Time()) {
				ws := e.Watch
				completedBefore[AnimeKey(ws.AniID, firstNonEmpty(ws.Title, ws.ParsedTitle))+":"+ws.Episode] = true
			}
			// A session that ended after the cutoff can still have played
			// inside the window; its hour buckets are counted below.
			if e.Kind != KindWatch || e.Watch == nil {
				continue
			}
		}
		loc := time.FixedZone("", e.TZ*60)
		if in {
			habits.event(e)
		}
		switch e.Kind {
		case KindWatch:
			ws := e.Watch
			if ws == nil {
				continue
			}
			ky.addPlay(ws, loc, w)
			if !in {
				continue
			}
			if ws.PlaySec < GlimpseSec {
				continue
			}
			sessions = append(sessions, ws)
			key := AnimeKey(ws.AniID, firstNonEmpty(ws.Title, ws.ParsedTitle))
			epKey := key + ":" + ws.Episode
			a := anime[key]
			if a == nil {
				a = &YearAnime{Key: key, AniID: ws.AniID, Title: firstNonEmpty(ws.Title, ws.ParsedTitle)}
				anime[key] = a
			}
			a.Sessions++
			ky.Sessions++
			habits.watch(ws, e.TZ, key)
			ky.PausedSec += ws.PausedSec
			if ws.ContentSec > ws.PlaySec {
				ky.SpeedUpSec += ws.ContentSec - ws.PlaySec
			}
			if ws.Completed {
				ky.Completed++
				a.Completed++
				if completedBefore[epKey] || completedInWin[epKey] {
					ky.Rewatched++
				}
				if !completedInWin[epKey] {
					completedInWin[epKey] = true
					a.UniqueEps++
				}
			}
			if ws.Party != "" {
				ky.PartySec += ws.PlaySec
			}
			for _, c := range ws.With {
				if c.ID <= 0 || c.Sec <= 0 {
					continue
				}
				p := people[c.ID]
				if p == nil {
					p = &YearPerson{ID: c.ID}
					people[c.ID] = p
				}
				if c.Name != "" {
					p.Name = c.Name
				}
				p.PlaySec += c.Sec
				if ws.Completed {
					p.Completed++
				}
			}
			// Sittings and marathons.
			if sit.Start == 0 || time.Duration(ws.Start-sitLastEnd)*time.Millisecond > SittingGap {
				sit = YearSitting{Start: ws.Start, TZ: e.TZ}
				sitMarathon = false
			}
			sitLastEnd = ws.End
			sit.Sec += ws.PlaySec
			if ws.Completed {
				sit.Completed++
			}
			if sit.Completed >= MarathonEps && !sitMarathon {
				sitMarathon = true
				ky.Marathons++
			}
			habits.h.MostInSitting = max(habits.h.MostInSitting, sit.Completed)
			if sit.Sec > ky.LongestSitting.Sec {
				ky.LongestSitting = sit
			}

		case KindAppStart:
			ky.Launches++

		case KindAppStop, KindAppUnclean:
			if e.Kind == KindAppUnclean {
				ky.Crashes++
			}
			if e.App != nil {
				for d, sec := range e.App.Days {
					if dateInWindow(d, w) {
						ky.AppSec += sec
					}
				}
			}

		case KindMangaChapter:
			ky.Chapters++

		case KindMangaSession:
			if e.Manga != nil {
				ky.MangaSec += e.Manga.ActiveSec
			}

		case KindPartyEnd:
			ky.Parties++
		}
	}

	for _, a := range anime {
		ky.Anime = append(ky.Anime, *a)
	}
	sort.Slice(ky.Anime, func(i, j int) bool {
		if ky.Anime[i].PlaySec != ky.Anime[j].PlaySec {
			return ky.Anime[i].PlaySec > ky.Anime[j].PlaySec
		}
		return ky.Anime[i].Key < ky.Anime[j].Key
	})
	for _, p := range people {
		ky.People = append(ky.People, *p)
	}
	sort.Slice(ky.People, func(i, j int) bool {
		if ky.People[i].PlaySec != ky.People[j].PlaySec {
			return ky.People[i].PlaySec > ky.People[j].PlaySec
		}
		return ky.People[i].ID < ky.People[j].ID
	})
	ky.Habits = habits.finish(ky.Days, w)
	results := ClassifyThemes(sessions)
	ky.Themes = CountThemes(results)
	ky.ThemeReliable, ky.ThemeTotal = ThemeCoverage(results)
	return ky
}

// addPlay adds a session's playing time that falls inside the window, by
// its hour buckets read in the session's zone.
func (ky *KoushinYear) addPlay(ws *WatchSession, loc *time.Location, w YearWindow) {
	add := func(t time.Time, sec float64) {
		if sec <= 0 || !w.Contains(t) {
			return
		}
		ky.PlaySec += sec
		ky.Hours[t.Hour()] += sec
		ky.Weekdays[t.Weekday()] += sec
		ky.Days[t.Format("2006-01-02")] += sec
	}
	if len(ws.Hours) == 0 {
		add(time.UnixMilli(ws.End).In(loc), ws.PlaySec)
		return
	}
	for _, h := range ws.Hours {
		add(time.Unix(h[0], 0).In(loc), float64(h[1]))
	}
}

// dateInWindow reports whether a local date ("2006-01-02") is in the window.
func dateInWindow(d string, w YearWindow) bool {
	t, err := time.Parse("2006-01-02", d)
	if err != nil {
		return false
	}
	return w.Contains(t)
}

// LateShare returns the share of playing time between 22:00 and 04:59.
func (ky *KoushinYear) LateShare() float64 {
	if ky.PlaySec <= 0 {
		return 0
	}
	late := 0.0
	for h := 22; h < 24; h++ {
		late += ky.Hours[h]
	}
	for h := 0; h < 5; h++ {
		late += ky.Hours[h]
	}
	return late / ky.PlaySec
}

// PeakHour returns the local hour with the most playing time (-1 if none).
func (ky *KoushinYear) PeakHour() int {
	if ky.PlaySec <= 0 {
		return -1
	}
	return argmax(ky.Hours[:])
}
