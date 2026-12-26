package record

// record.go connects Koushin to its local statistics (internal/stats).
//
// Everything is recorded automatically in the background, stored encrypted in
// %AppData%\Koushin\.state, and never sent anywhere. Recording never blocks:
// if statistics are off (no key in this build, or the files can't be opened),
// every helper here does nothing.

import (
	"errors"
	"fmt"
	"path/filepath"
	"strings"
	"time"

	"koushin/internal/config"
	"koushin/internal/stats"
	"koushin/internal/util"
)

// DB is nil when statistics are off.
var DB *stats.Store

// LiveEvery is how often the in-progress session is checkpointed for
// crash recovery.
const LiveEvery = 30 * time.Second

func Dir() string { return filepath.Join(util.AppDataDir(), ".state") }

// Start opens the statistics store and records this launch.
func Start(firstRun, autostart bool) {
	stats.Logf = func(format string, args ...any) { util.Log(fmt.Sprintf(format, args...)) }
	codec, err := stats.ProductionCodec()
	if err != nil {
		if errors.Is(err, stats.ErrNoKey) {
			util.Log("stats: off (this build has no statistics key)")
		} else {
			util.Log("stats: off: ", err.Error())
		}
		return
	}
	s, err := stats.Open(Dir(), codec, stats.Options{})
	if err != nil {
		util.Log("stats: off: ", err.Error())
		return
	}
	DB = s
	util.Log("stats: on (", Dir(), ")")
	Event(stats.Event{Kind: stats.KindAppStart, App: &stats.AppInfo{
		Version: config.Version, Autostart: autostart, FirstRun: firstRun,
	}})
}

// Close records the clean shutdown and writes everything to disk.
func Close() { DB.Close() }

func Event(e stats.Event) { DB.Record(e) }

func Setting(key string, on bool) {
	Event(stats.Event{Kind: stats.KindSetting, Setting: &stats.SettingInfo{Key: key, Value: on}})
}

func Feature(name string) { Event(stats.Event{Kind: stats.KindFeature, Feature: name}) }

func AniList(kind string, info stats.AniListInfo) {
	Event(stats.Event{Kind: kind, AniList: &info})
}

func Update(kind string, info stats.UpdateInfo) {
	Event(stats.Event{Kind: kind, Update: &info})
}

// Party records a watch party event.
func Party(kind string, info stats.PartyInfo) {
	Event(stats.Event{Kind: kind, Party: &info})
}

// ErrRateLimited is AniList's "too many requests". It's defined here so
// ErrorClass can recognise it.
var ErrRateLimited = errors.New("anilist rate limited")

// ErrorClass shortens an error to a stable category for statistics.
func ErrorClass(err error) string {
	switch {
	case err == nil:
		return ""
	case errors.Is(err, ErrRateLimited):
		return "rate-limited"
	}
	msg := err.Error()
	for _, c := range []string{"timeout", "deadline", "connection refused", "no such host", "http 4", "http 5", "no match", "no acceptable match"} {
		if strings.Contains(strings.ToLower(msg), c) {
			return c
		}
	}
	if len(msg) > 60 {
		msg = msg[:60]
	}
	return msg
}
