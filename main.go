package main

import (
	"context"
	"errors"
	"fmt"
	"net"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"

	"koushin/internal/stats"
	"koushin/internal/wrapped"

	"github.com/5rahim/habari"
	"github.com/natefinch/npipe"
)

// resolveRequest is sent when the user picks a different AniList entry for
// the series that is currently playing, so the loop re-resolves it.
type resolveRequest struct {
	SeriesKey string
	MediaID   int
}

var resolveCh = make(chan resolveRequest, 8)

// instanceListener receives invite links forwarded by later launches.
var instanceListener net.Listener

// presenceCache holds what is currently shown for the playing file.
type presenceCache struct {
	mu           sync.Mutex
	lastAni      string
	lastEp       string
	lastCover    string
	lastAniID    int
	lastTotalEps int
	lastRewatch  bool
}

func (c *presenceCache) clear() {
	c.mu.Lock()
	c.lastAni, c.lastEp, c.lastCover = "", "", ""
	c.lastAniID, c.lastTotalEps = 0, 0
	c.lastRewatch = false
	c.mu.Unlock()
}

func (c *presenceCache) snapshot() (name, ep, cover string, aniID, totalEps int, rewatch bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.lastAni, c.lastEp, c.lastCover, c.lastAniID, c.lastTotalEps, c.lastRewatch
}

// playbackSnapshot is the host's playback state, shared with watch party viewers.
type playbackSnapshot struct {
	Anime      string
	Episode    string
	AniID      int
	TotalEps   int
	CoverURL   string
	Rewatching bool
	Paused     bool
	Pos        float64
	Dur        float64
	Ready      bool
}

func main() {
	setupWrapped()
	// Single-instance guard: a second copy hands its invite link (if any) to
	// the running one and exits.
	args, exit := wrapped.Flags(os.Args[1:]) // before the guard: a preview runs beside Koushin
	if exit {
		return
	}
	autostart, link := parseArgs(args)
	ln, err := net.Listen("tcp", instanceAddr)
	if err != nil && hasArg(os.Args[1:], updatedFlag) {
		// Started by an update: the old version is still closing.
		ln, err = waitForInstanceSlot(30 * time.Second)
	}
	if err != nil {
		forwardToRunningInstance(link)
		return
	}
	defer ln.Close()
	instanceListener = ln
	cleanupUpdateFiles()

	firstRun := !fileExists(store.file())
	cfg := loadConfig()
	store.Load()
	loadZeroBasedSignatures()

	if firstRun {
		store.mu.Lock()
		store.RunOnStartup = true
		store.mu.Unlock()
		store.Save()
	}
	store.mu.RLock()
	runOnStartup := store.RunOnStartup
	store.mu.RUnlock()
	if err := setWindowsRunOnStartup(runOnStartup); err != nil {
		logAppend("startup: failed to apply auto-start setting: ", err.Error())
	}
	if err := ensureStartMenuShortcut(); err != nil {
		logAppend("startmenu: failed to ensure shortcut: ", err.Error())
	}
	if err := registerURLProtocol(); err != nil {
		logAppend("protocol: failed to register koushin:// links: ", err.Error())
	}

	overrides.Load()
	rotateLog()
	initStats(firstRun, autostart)
	startupLink = link
	runWithTray(func(ctx context.Context) { run(ctx, cfg) }, func() {
		partyShutdown()
		closeStats()
	})
}

// startupLink is a koushin:// invite link Koushin was started with, if any.
var startupLink string

// waitForInstanceSlot keeps trying to become the running Koushin while the
// previous version finishes closing after an update.
func waitForInstanceSlot(limit time.Duration) (net.Listener, error) {
	deadline := time.Now().Add(limit)
	for {
		ln, err := net.Listen("tcp", instanceAddr)
		if err == nil || time.Now().After(deadline) {
			return ln, err
		}
		time.Sleep(250 * time.Millisecond)
	}
}

func hasArg(args []string, flag string) bool {
	for _, a := range args {
		if a == flag {
			return true
		}
	}
	return false
}

// parseArgs separates Koushin's own flags from an invite link argument.
func parseArgs(args []string) (autostart bool, link string) {
	for _, a := range args {
		switch {
		case a == autostartFlag:
			autostart = true
		case strings.HasPrefix(a, "--"):
		case link == "":
			link = a
		}
	}
	return autostart, link
}

func run(ctx context.Context, cfg Config) {
	mgr := &discordManager{}
	defer mgr.close(cfg.DiscordAppID)
	var suwayomi sync.WaitGroup
	suwayomi.Add(1)
	go func() {
		defer suwayomi.Done()
		runSuwayomiRPC(ctx, cfg)
	}()
	defer suwayomi.Wait() // so its last reading session is recorded before exit

	if !discordRPCEnabled() {
		discordApplyActivity(cfg.DiscordAppID, mgr, nil)
	}

	defer statsViewerEnd("app-exit")
	for ctx.Err() == nil {
		wrapped.Tick(ctx)
		if partyViewing() {
			partyApplyViewerPresence(ctx, cfg, mgr)
			sleepCtx(ctx, 500*time.Millisecond)
			continue
		}
		statsViewerEnd("party-left")
		viewerThemesShowing(ctx, "", partyState{})
		conn, err := npipe.DialTimeout(cfg.MpvPipe, 2*time.Second)
		if err != nil {
			discordApplyActivity(cfg.DiscordAppID, mgr, nil)
			traySetIdle()
			sleepCtx(ctx, 1500*time.Millisecond)
			continue
		}

		runLoop(ctx, cfg, newMpvClient(conn), mgr)
		traySetIdle()
		sleepCtx(ctx, time.Second)
	}
}

// sleepCtx sleeps for d or until ctx is cancelled, whichever comes first.
func sleepCtx(ctx context.Context, d time.Duration) {
	t := time.NewTimer(d)
	defer t.Stop()
	select {
	case <-ctx.Done():
	case <-t.C:
	}
}

// resolveAniList finds the AniList entry for a file, honouring a manual
// override for the series. Rate-limit errors are returned as-is so the
// caller can back off and retry.
// method reports how the match was made: "manual" (a saved "Select correct
// anime" choice) or "auto".
func resolveAniList(ctx context.Context, seriesKey, title string, wantYear, wantSeason int, ua string) (name, cover string, id, totalEps int, method string, err error) {
	if mid := overrides.Get(seriesKey); mid > 0 {
		m, err := getAniListMediaByID(ctx, mid, ua)
		if err == nil {
			return mediaLiteTitle(m), m.CoverImage.Large, m.ID, m.Episodes, "manual", nil
		}
		if errors.Is(err, errAniListRateLimited) {
			return "", "", 0, 0, "manual", err
		}
	}
	name, cover, id, totalEps, err = findAniList(ctx, title, wantYear, wantSeason, ua)
	return name, cover, id, totalEps, "auto", err
}

// warnIfFiller shows a one-time message box if the episode is listed as
// filler on animefillerlist.com.
func warnIfFiller(aid int, aname string, epNum int, titles []string) {
	if !markFillerWarned(aid, epNum) {
		return
	}
	c, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()

	fi, err := getFillerInfo(c, aid, titles)
	if err != nil {
		logAppend("filler: lookup failed: ", err.Error())
		return
	}
	if fi.FillerEps[epNum] {
		statsAniList(stats.KindFillerWarning, stats.AniListInfo{AniID: aid, Title: aname, Episode: epNum})
		msg := fmt.Sprintf("You are watching a filler episode:\n\n%s - episode %d\n\n(From animefillerlist.com)", aname, epNum)
		messageBox("Koushin: Filler episode", msg, mbOK|mbIconInfo)
	}
}

func runLoop(ctx context.Context, cfg Config, mpv *mpvClient, mgr *discordManager) {
	defer mpv.Close()

	cache := &presenceCache{}
	smooth := &progSmooth{}
	mpvTicker := time.NewTicker(cfg.PollInterval)
	defer mpvTicker.Stop()
	// Between-poll refreshes are only needed with slow polling (POLL_MS > 1000).
	var uiTick <-chan time.Time
	if cfg.PollInterval > time.Second {
		uiTicker := time.NewTicker(time.Second)
		defer uiTicker.Stop()
		uiTick = uiTicker.C
	}

	var (
		currentFileKey  string
		lastMpvUpdateAt time.Time
		playing         bool
		ready           bool
		reported        = make(map[string]bool) // "aniID:episode" already synced
	)
	clearTrackingState()

	// Statistics: one tracker follows playback from the same mpv polls.
	tracker := &stats.Tracker{MaxGap: max(2*time.Second, 2*cfg.PollInterval)}
	var liveAt time.Time
	var infoGen int      // mpv file info already given to the tracker
	var themesSeen int64 // AnimeThemes result already given to the tracker
	connectedAt := time.Now()
	endReason := "app-exit"
	statsRecord(stats.Event{Kind: stats.KindMpvConnect})
	endWatch := func(reason string) {
		finishWatch(tracker.End(time.Now(), reason))
		statsDB.SetLiveWatch("mpv", nil)
	}
	defer func() {
		trayClearThemes()
		endWatch(endReason)
		statsRecord(stats.Event{Kind: stats.KindMpvDisconnect, App: &stats.AppInfo{
			Sec: time.Since(connectedAt).Seconds(), Reason: endReason,
		}})
	}()

	setPresence := func(activity map[string]any) {
		discordApplyActivity(cfg.DiscordAppID, mgr, activity)
	}

	stopPlayback := func() {
		playing = false
		ready = false
		currentFileKey = ""
		smooth.reset()
		cache.clear()
		clearTrackingState()
		trayClearThemes()
		setPresence(nil)
		traySetIdle()
	}

	// position returns the smoothed playback position. Until mpv reports a
	// duration the position is pinned to 0.
	position := func() (pos, dur float64, paused bool) {
		pos, dur, paused = smooth.estimate()
		if !ready {
			pos = 0
		}
		return
	}

	publishHostState := func() {
		aname, ep, cover, aniID, totalEps, rewatch := cache.snapshot()
		pos, dur, paused := position()
		partyPublish(playbackSnapshot{
			Anime:      strings.TrimSpace(aname),
			Episode:    strings.TrimSpace(ep),
			AniID:      aniID,
			TotalEps:   totalEps,
			CoverURL:   strings.TrimSpace(cover),
			Rewatching: rewatch,
			Paused:     paused,
			Pos:        pos,
			Dur:        dur,
			Ready:      ready && playing,
		})
	}

	pushEstimated := func() {
		if !playing {
			return
		}
		aname, ep, cover, aniID, totalEps, rewatch := cache.snapshot()
		pos, dur, paused := position()

		episodeLabel := ""
		if strings.TrimSpace(ep) != "" {
			if totalEps > 0 {
				episodeLabel = fmt.Sprintf("%s/%d", ep, totalEps)
			} else {
				episodeLabel = ep + "/??"
			}
		}

		act := buildActivity(aname, episodeLabel, cover, cfg.SmallImage, anilistURL(aniID), pos, dur, paused, rewatch)
		if !ready {
			delete(act, "timestamps")
		}
		setPresence(act)

		percent := -1
		if dur > 0 {
			percent = min(max(int(pos/dur*100+0.5), 0), 100)
		}
		traySetWatching(aname, ep, percent, totalEps)
	}

	// onNewFile parses the file name, resolves it on AniList and refreshes
	// everything that depends on the current show.
	onNewFile := func(key string, st mpvState) {
		trayThemesFor(key) // hides the previous file's OP/ED
		md := habari.Parse(key)
		title, ep := pickEpisode(md, fallbackTitleFrom(st))
		ep = applyZeroBasedEpisodeFix(firstNonEmpty(st.Path, st.FileName), key, ep)
		wantYear := wantYearFrom(md, key, st.MediaTitle)
		wantSeason := wantSeasonFrom(key, title, st.MediaTitle)
		seriesKey := seriesKeyForOverride(key, title, st.MediaTitle, wantYear, wantSeason)

		curTrack.mu.Lock()
		curTrack.Active = true
		curTrack.SeriesKey = seriesKey
		curTrack.ParsedTitle = title
		curTrack.MediaTitle = st.MediaTitle
		curTrack.WantYear = wantYear
		curTrack.WantSeason = wantSeason
		curTrack.LastFileKey = key
		curTrack.mu.Unlock()
		setCorrectionMenuActive(seriesKey != "")

		// Resolve on AniList, backing off for up to a minute while rate limited.
		var (
			aname, cover  string
			aid, totalEps int
			method        string
			aerr          error
		)
		const maxWait = 60 * time.Second
		wait, totalWait := 5*time.Second, time.Duration(0)
		for attempt := 1; ; attempt++ {
			qctx, cancel := context.WithTimeout(ctx, 8*time.Second)
			aname, cover, aid, totalEps, method, aerr = resolveAniList(qctx, seriesKey, title, wantYear, wantSeason, cfg.UserAgent)
			cancel()

			if aerr == nil || !errors.Is(aerr, errAniListRateLimited) || totalWait >= maxWait || ctx.Err() != nil {
				break
			}
			wait = min(wait, maxWait-totalWait)
			traySetResolving(title, ep, wait, attempt)
			sleepCtx(ctx, wait)
			totalWait += wait
		}

		if aerr != nil {
			logAppend("AniList lookup failed: ", aerr.Error())
			aname, cover, aid, totalEps = title, "", 0, 0
			method = "failed"
		}
		if strings.TrimSpace(ep) == "" && totalEps == 1 {
			ep = "1"
		}
		statsAniList(stats.KindAniListMatch, stats.AniListInfo{
			AniID: aid, Title: firstNonEmpty(aname, title), Method: method,
			Error: errorClass(aerr), WaitSec: totalWait.Seconds(),
		})

		rewatch := anilistIsRewatching(ctx, aid)
		source := "local"
		if strings.Contains(st.Path, "://") {
			source = "stream"
		}
		tracker.SetMeta(key, stats.Meta{
			AniID: aid, Title: aname, ParsedTitle: title, Episode: ep, EpTitle: md.EpisodeTitle,
			TotalEps: totalEps, Season: wantSeason, Year: wantYear,
			Group: md.ReleaseGroup, Resolution: md.VideoResolution,
			FileName: filepath.Base(firstNonEmpty(st.FileName, st.MediaTitle)), Source: source,
			Resolved: method, Rewatch: rewatch,
		})
		cache.mu.Lock()
		cache.lastAni = aname
		cache.lastEp = ep
		cache.lastCover = cover
		cache.lastAniID = aid
		cache.lastTotalEps = totalEps
		cache.lastRewatch = rewatch
		cache.mu.Unlock()

		curTrack.mu.Lock()
		curTrack.LastAniID = aid
		curTrack.LastTotalEps = totalEps
		curTrack.LastTitle = aname
		curTrack.LastCover = cover
		curTrack.mu.Unlock()

		traySetWatching(aname, ep, -1, totalEps)
		reported = make(map[string]bool)
		if aid > 0 {
			go lookupThemes(ctx, key, aid, ep, totalEps)
		}

		if store.warnFiller() && aid > 0 {
			if epNum, err := strconv.Atoi(strings.TrimSpace(ep)); err == nil && epNum > 0 {
				titles := []string{aname, strings.TrimSpace(title), strings.TrimSpace(key), strings.TrimSpace(st.MediaTitle)}
				go warnIfFiller(aid, aname, epNum, titles)
			}
		}
	}

	// syncProgressIfDue updates AniList once an episode is ~80% watched.
	syncProgressIfDue := func(st mpvState) {
		if !ready || st.Pause || st.Duration <= 0 || st.TimePos/st.Duration < 0.80 {
			return
		}
		_, epStr, _, aid, totalEps, _ := cache.snapshot()
		epNum, err := strconv.Atoi(epStr)
		if aid <= 0 || err != nil || epNum <= 0 {
			return
		}
		k := fmt.Sprintf("%d:%d", aid, epNum)
		if reported[k] {
			return
		}
		reported[k] = true
		partyPublishSync(aid, epNum, totalEps)

		if !anilistTrackingEnabled() {
			return
		}
		store.mu.RLock()
		tok, uid := store.AccessToken, store.UserID
		store.mu.RUnlock()
		c, cancel := context.WithTimeout(ctx, 8*time.Second)
		defer cancel()
		res, err := syncAniListProgressInfo(c, tok, uid, aid, epNum, totalEps)
		if err != nil {
			logAppend("AniList sync error: ", err.Error())
		} else {
			tracker.MarkSynced()
		}
		statsAniList(stats.KindAniListSync, res.statsInfo(uid, aid, epNum, totalEps, "auto", err))
	}

	for {
		select {
		case <-ctx.Done():
			return

		case rr := <-resolveCh:
			curTrack.mu.RLock()
			active, seriesKey := curTrack.Active, curTrack.SeriesKey
			curTrack.mu.RUnlock()
			if active && seriesKey != "" && rr.SeriesKey == seriesKey {
				currentFileKey = "" // forces a re-resolve on the next tick
			}

		case <-mpvTicker.C:
			wrapped.Tick(ctx)
			if partyViewing() {
				partyApplyViewerPresence(ctx, cfg, mgr)
				continue
			}
			statsViewerEnd("party-left")
			viewerThemesShowing(ctx, "", partyState{})
			st, err := mpv.state()
			if err != nil {
				partyPublishIdle()
				stopPlayback()
				switch {
				case errors.Is(err, errMpvNoFile) && mpv.alive():
					endWatch("idle")
					continue // mpv is open but idle
				case errors.Is(err, errMpvNoFile), isPipeGone(err):
					logAppend("mpv: connection closed, reconnecting")
				default:
					logAppend("mpv: ", err.Error())
				}
				endReason = "mpv-closed"
				return
			}

			playing = true
			if st.Duration > 0 {
				ready = true
			}
			smooth.updateFromMPV(st.TimePos, st.Duration, st.Pause)
			lastMpvUpdateAt = time.Now()

			key := firstNonEmpty(st.FileName, st.MediaTitle)
			// mpv's idle screen reports its own name as the title.
			lowerKey := strings.ToLower(strings.TrimSpace(key))
			idleScreen := lowerKey == "mpv" || strings.HasPrefix(lowerKey, "mpv v")
			if key != "" && !idleScreen {
				now := time.Now()
				finishWatch(tracker.Observe(stats.Obs{Now: now, Key: key, Pos: st.TimePos, Dur: st.Duration, Speed: st.Speed, Paused: st.Pause}))
				tracker.SetContext(currentPartyRole(), discordRPCEnabled())
				if st.FileInfoGen != infoGen {
					infoGen = st.FileInfoGen
					tracker.SetFileInfo(key, st.FileInfo)
				}
				if tkey, refs, ok := takeThemes(&themesSeen); ok && tkey == key {
					tracker.SetThemes(key, refs)
				}
				if now.Sub(liveAt) >= statsLiveEvery {
					liveAt = now
					statsDB.SetLiveWatch("mpv", tracker.Live())
				}
			}
			if key != "" && key != currentFileKey {
				if idleScreen {
					endWatch("idle")
					stopPlayback()
					continue
				}
				currentFileKey = key
				ready = st.Duration > 0
				onNewFile(key, st)
				pushEstimated()
				publishHostState()
				continue
			}

			syncProgressIfDue(st)
			pushEstimated()
			publishHostState()

		case <-uiTick:
			if partyViewing() {
				partyApplyViewerPresence(ctx, cfg, mgr)
				continue
			}
			// With slow mpv polling, keep the presence ticking between polls.
			if playing && cfg.PollInterval > time.Second && !lastMpvUpdateAt.IsZero() {
				pushEstimated()
				publishHostState()
			}
		}
	}
}
