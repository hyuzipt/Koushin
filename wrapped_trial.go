//go:build !release || wrappedtest

package main

// wrapped_trial.go: a test Wrapped, before the real one. For development only:
// public releases are built without this file (see wrapped_trial_release.go).
// Build a copy that has it with .\build.ps1 -WrappedTest, then:
//
//	Koushin-test.exe --wrapped-test         make (or reopen) a test Wrapped of
//	                                        this year so far and open it
//	Koushin-test.exe --wrapped-test-delete  delete it, so the next
//	                                        --wrapped-test makes a fresh one
//
// It's built exactly like the real Wrapped (your Koushin statistics plus your
// AniList account), but covers 1 January up to and including today, and is
// kept in its own folder (.state\wrapped-test). The real Wrapped, its tray
// item and its date are not affected: on its date it's generated as usual.
//
// It needs the statistics key, which plain development builds don't have, and
// can run while Koushin is running: statistics journals are safe to read
// (only the last ~30 seconds and an episode still playing aren't in them yet).

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"time"

	"golang.org/x/sys/windows"

	"koushin/internal/stats"
)

// wrappedTestBuild is false in public releases (wrapped_trial_release.go).
const wrappedTestBuild = true

const wrappedTestTitle = "Koushin Wrapped (test)"

func wrappedTestDir() string { return filepath.Join(statsDir(), "wrapped-test") }

// wrappedTestDates covers this year up to and including today.
func wrappedTestDates(now time.Time) wrappedDates {
	y, m, d := now.Date()
	ty, tm, td := now.AddDate(0, 0, 1).Date()
	return wrappedDates{PeriodStart: date(y, m, d), Cutoff: date(ty, tm, td), PeriodEnd: date(ty, tm, td)}
}

// wrappedTestFlag runs the test Wrapped's command-line flags. It reports
// whether a was one of them.
func wrappedTestFlag(a string) bool {
	switch a {
	case "--wrapped-test":
		wrappedTest()
	case "--wrapped-test-delete":
		wrappedTestDelete()
	default:
		return false
	}
	return true
}

func wrappedTest() {
	codec := wrappedCodec()
	if codec == nil {
		messageBox(wrappedTestTitle, "A test Wrapped needs a test build (.\\build.ps1 -WrappedTest): development builds have statistics off.\n\nIn a development build, use --wrapped-preview instead.", mbOK|mbIconError)
		return
	}
	store.Load()
	wrappedOpeningWait = 0 // a test opens right away, with or without the audio
	now := time.Now()
	year, dir := now.Year(), wrappedTestDir()

	if !stats.WrappedExists(dir, year) {
		// One at a time: two would share AniList's limit and slow each other down.
		name, _ := windows.UTF16PtrFromString("KoushinWrappedTest")
		if h, err := windows.CreateMutex(nil, true, name); errors.Is(err, windows.ERROR_ALREADY_EXISTS) {
			_ = windows.CloseHandle(h)
			messageBox(wrappedTestTitle, "A test Wrapped is already being made. It opens in your browser when it's ready.", mbOK|mbIconInfo)
			return
		} else if err == nil {
			defer windows.CloseHandle(h)
		}
		go messageBox(wrappedTestTitle, "Making a test Wrapped from your Koushin statistics and AniList so far.\n\n"+
			"It takes a minute or two and opens in your browser when it's ready. If AniList is busy it takes longer: it waits and goes on by itself. You can close this message.", mbOK|mbIconInfo)
		ctx, cancel := context.WithTimeout(context.Background(), 3*time.Hour)
		start := time.Now()
		n, err := wrappedGenerate(ctx, dir, year, wrappedTestDates(now), codec)
		// Like the real one, it keeps trying, except when AniList refuses the
		// account or nothing was even requested.
		var refused errAniListGraphQL
		for err != nil && n > 0 && !errors.As(err, &refused) && ctx.Err() == nil {
			logAppend("wrapped test: ", err.Error(), "; trying again in a minute")
			if sleepErr(ctx, time.Minute) == nil {
				n, err = wrappedGenerate(ctx, dir, year, wrappedTestDates(now), codec)
			}
		}
		cancel()
		if err != nil {
			msg := err.Error()
			if errors.Is(err, errWrappedNothing) {
				msg = "There's nothing to show yet: you're not signed in to AniList and Koushin hasn't recorded any watching this year."
			}
			logAppend("wrapped test: ", err.Error())
			messageBox(wrappedTestTitle, "The test Wrapped couldn't be made.\n\n"+msg, mbOK|mbIconError)
			return
		}
		logAppend(fmt.Sprintf("wrapped test: made %d (%d AniList requests, %s)", year, n, time.Since(start).Round(time.Second)))
	}

	plain, err := stats.LoadWrapped(dir, codec, year)
	var b wrappedBundle
	if err == nil {
		err = json.Unmarshal(plain, &b)
	}
	if err != nil {
		logAppend("wrapped test: ", err.Error())
		messageBox(wrappedTestTitle, "The test Wrapped couldn't be opened.\n\n"+err.Error()+"\n\nDelete it with --wrapped-test-delete and try again.", mbOK|mbIconError)
		return
	}
	b.Audio = loadOpeningAudio(dir, year)
	done := make(chan struct{})
	s, err := wrappedServe(year, &b, func() { close(done) })
	if err != nil {
		logAppend("wrapped test: ", err.Error())
		return
	}
	openBrowser(s.url)
	<-done // the page server stops soon after the page is closed
}

func wrappedTestDelete() {
	dir := wrappedTestDir()
	if _, err := os.Stat(dir); errors.Is(err, os.ErrNotExist) {
		messageBox(wrappedTestTitle, "There's no test Wrapped to delete.", mbOK|mbIconInfo)
		return
	}
	if err := os.RemoveAll(dir); err != nil {
		messageBox(wrappedTestTitle, "The test Wrapped couldn't be deleted.\n\n"+err.Error(), mbOK|mbIconError)
		return
	}
	logAppend("wrapped test: deleted")
	messageBox(wrappedTestTitle, "Test Wrapped deleted. Your real Wrapped isn't affected.", mbOK|mbIconInfo)
}
