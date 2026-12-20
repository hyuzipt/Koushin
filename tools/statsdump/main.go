// statsdump is a developer tool that shows what Koushin's statistics contain.
// It only reads (safe while Koushin is running) and needs the same key as
// the Koushin build that wrote the data, so build it with -tags release:
//
//	go run -tags release ./tools/statsdump            overview + last 30 events
//	go run -tags release ./tools/statsdump -events 100
//	go run -tags release ./tools/statsdump -json      full summary as JSON
//	go run -tags release ./tools/statsdump -themes    every OP/ED classification
//
// It isn't part of Koushin.exe.
package main

import (
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"

	"koushin/internal/stats"
)

func main() {
	dir := flag.String("dir", defaultDir(), "statistics folder")
	nEvents := flag.Int("events", 30, "how many recent events to list")
	asJSON := flag.Bool("json", false, "print the full summary as JSON")
	allThemes := flag.Bool("themes", false, "list the OP/ED classification of every episode")
	flag.Parse()

	codec, err := stats.ProductionCodec()
	if errors.Is(err, stats.ErrNoKey) {
		fail("no key: run with -tags release (and internal/stats/key_release.go in place)")
	} else if err != nil {
		fail(err.Error())
	}
	if _, err := os.Stat(*dir); err != nil {
		fail("no statistics folder at " + *dir + " (has a release build of Koushin run yet?)")
	}

	sum := stats.NewSummary()
	var all []stats.Event
	err = stats.ReadEvents(*dir, codec, time.Unix(0, 0), time.Now().Add(24*time.Hour), func(e stats.Event) {
		all = append(all, e)
	})
	if err != nil {
		fail("reading: " + err.Error())
	}
	for i := range all {
		sum.Apply(&all[i])
	}
	if *asJSON {
		enc := json.NewEncoder(os.Stdout)
		enc.SetIndent("", "  ")
		_ = enc.Encode(sum)
		return
	}

	t := sum.All
	fmt.Printf("Folder: %s\n", *dir)
	fmt.Printf("Events: %d\n\n", len(all))
	fmt.Printf("Watching:  %s played, %d viewings (%d completed, %d rewatched), %d glimpses\n",
		dur(t.PlaySec), t.Sessions, t.Completed, t.Rewatched, t.Glimpses)
	fmt.Printf("           %d pauses, %d seeks, %d restarts, %d sittings, %d marathons\n",
		t.Pauses, t.Seeks, t.Restarts, t.Sittings, t.Marathons)
	fmt.Printf("App:       %d launches, %s open\n", t.Launches, dur(t.AppSec))
	fmt.Printf("AniList:   %d syncs\n", t.Syncs)
	fmt.Printf("Manga:     %d chapters, %d sessions\n", t.Chapters, t.MangaSessions)
	cur, best := sum.WatchStreak(time.Now().Format("2006-01-02"))
	fmt.Printf("Streak:    %d days (best %d), peak hour %02d:00\n", cur, best, sum.PeakHour())

	if len(sum.Anime) > 0 {
		fmt.Println("\nAnime:")
		list := make([]*stats.AnimeStats, 0, len(sum.Anime))
		for _, a := range sum.Anime {
			list = append(list, a)
		}
		sort.Slice(list, func(i, j int) bool { return list[i].PlaySec > list[j].PlaySec })
		for _, a := range list {
			fmt.Printf("  %-40s %8s  %d viewings, %d completed\n", cut(a.Title, 40), dur(a.PlaySec), a.Sessions, a.Completed)
		}
	}

	if top := sum.TopPeople(0, 20); len(top) > 0 {
		fmt.Println("\nWatch party people:")
		for _, id := range top {
			ps := sum.People[id]
			fmt.Printf("  %-25s %8s together, %d episodes, %d parties\n", cut(ps.Name, 25), dur(ps.PlaySec), ps.Completed, ps.Parties)
		}
	}

	var watches []*stats.WatchSession
	for i := range all {
		if all[i].Kind == stats.KindWatch && all[i].Watch != nil {
			watches = append(watches, all[i].Watch)
		}
	}
	themes := stats.ClassifyThemes(watches)
	if len(themes) > 0 {
		rel, total := stats.ThemeCoverage(themes)
		fmt.Printf("\nOpenings & endings (AnimeThemes; skip data reliable for %d of %d):\n", rel, total)
		for i, c := range stats.CountThemes(themes) {
			if i == 15 {
				break
			}
			fmt.Printf("  %-4s %-30s %-22s %3d episodes, %d watched, %d skipped\n", c.Theme.Slug,
				cut(c.Theme.Song, 30), cut(c.Theme.Artist, 22), c.Episodes, c.Watched, c.Skipped)
		}
		if *allThemes {
			fmt.Println()
			for _, r := range themes {
				fmt.Printf("  %-30s ep %-4s %-4s %-8s %-9s %s\n", cut(r.Title, 30), r.Episode, r.Theme.Slug, r.Status, r.Method, r.Confidence)
			}
		}
	}

	if *nEvents > 0 && len(all) > 0 {
		fmt.Println("\nRecent events:")
		start := max(0, len(all)-*nEvents)
		for _, e := range all[start:] {
			fmt.Printf("  %s  %-15s %s\n", time.UnixMilli(e.T).Format("2006-01-02 15:04:05"), e.Kind, describe(e))
		}
	}
	fmt.Println("\n(The episode playing right now is added when it ends.)")
}

func describe(e stats.Event) string {
	switch {
	case e.Watch != nil:
		w := e.Watch
		s := fmt.Sprintf("%s ep %s: played %s, %.0f%% reached", w.Title, w.Episode, dur(w.PlaySec), 100*ratio(w.MaxPos, w.Duration))
		if w.Completed {
			s += ", completed"
		}
		if len(w.Seeks) > 0 {
			s += fmt.Sprintf(", %d seeks", len(w.Seeks))
		}
		if len(w.Chapters) > 0 {
			s += fmt.Sprintf(", %d chapters", len(w.Chapters))
		}
		for _, t := range w.Themes {
			s += ", " + t.Slug
			if !t.Exact {
				s += "?"
			}
		}
		if w.AudioLang != "" || w.HasSubs {
			s += ", audio " + orDash(w.AudioLang) + " subs " + orDash(w.SubLang)
		}
		return s + " (" + w.EndReason + ")"
	case e.AniList != nil:
		a := e.AniList
		s := fmt.Sprintf("%s (#%d)", a.Title, a.AniID)
		if a.Episode > 0 {
			s += fmt.Sprintf(" ep %d", a.Episode)
		}
		if a.Method != "" {
			s += " via " + a.Method
		}
		if a.Error != "" {
			s += " error: " + a.Error
		}
		return s
	case e.Manga != nil:
		return fmt.Sprintf("%s ch %v", e.Manga.Title, e.Manga.Chapter)
	case e.Setting != nil, e.Party != nil, e.Update != nil, e.App != nil:
		b, _ := json.Marshal(firstNonNil(e))
		return string(b)
	case e.Feature != "":
		return e.Feature
	}
	return ""
}

func orDash(s string) string {
	if s == "" {
		return "-"
	}
	return s
}

func firstNonNil(e stats.Event) any {
	switch {
	case e.Setting != nil:
		return e.Setting
	case e.Party != nil:
		return e.Party
	case e.Update != nil:
		return e.Update
	}
	return e.App
}

func ratio(a, b float64) float64 {
	if b <= 0 {
		return 0
	}
	return a / b
}

func dur(sec float64) string {
	d := time.Duration(sec) * time.Second
	if d < time.Minute {
		return d.String()
	}
	return strings.TrimSuffix(d.Round(time.Minute).String(), "0s")
}

func cut(s string, n int) string {
	r := []rune(s)
	if len(r) <= n {
		return s
	}
	return string(r[:n-1]) + "…"
}

func defaultDir() string {
	base, _ := os.UserConfigDir()
	return filepath.Join(base, "Koushin", ".state")
}

func fail(msg string) {
	fmt.Fprintln(os.Stderr, "statsdump:", msg)
	os.Exit(1)
}
