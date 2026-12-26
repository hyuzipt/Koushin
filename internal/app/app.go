package app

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

	"github.com/5rahim/habari"
	"github.com/natefinch/npipe"

	"koushin/internal/anilist"
	"koushin/internal/anime"
	"koushin/internal/config"
	"koushin/internal/discord"
	"koushin/internal/mpv"
	"koushin/internal/record"
	"koushin/internal/relay"
	"koushin/internal/stats"
	"koushin/internal/suwayomi"
	"koushin/internal/util"
	"koushin/internal/winapi"
	"koushin/internal/wrapped"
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

func Main() {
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

	firstRun := !util.FileExists(config.Store.File())
	cfg := config.Load()
	config.Store.Load()
	anime.LoadZeroBasedSignatures()

	if firstRun {
		config.Store.Mu.Lock()
		config.Store.RunOnStartup = true
		config.Store.Mu.Unlock()
		config.Store.Save()
	}
	config.Store.Mu.RLock()
	runOnStartup := config.Store.RunOnStartup
	config.Store.Mu.RUnlock()
	if err := winapi.SetRunOnStartup(runOnStartup); err != nil {
		util.Log("startup: failed to apply auto-start setting: ", err.Error())
	}
	if err := winapi.EnsureStartMenuShortcut(); err != nil {
		util.Log("startmenu: failed to ensure shortcut: ", err.Error())
	}
	if err := winapi.RegisterURLProtocol(); err != nil {
		util.Log("protocol: failed to register koushin:// links: ", err.Error())
	}

	config.Overrides.Load()
	util.RotateLog()
	record.Start(firstRun, autostart)
	startupLink = link
	runWithTray(func(ctx context.Context) { run(ctx, cfg) }, func() {
		partyShutdown()
		record.Close()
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
		case a == winapi.AutostartFlag:
			autostart = true
		case strings.HasPrefix(a, "--"):
		case link == "":
			link = a
		}
	}
	return autostart, link
}

func run(ctx context.Context, cfg config.Config) {
	mgr := &discord.Manager{}
	defer mgr.Close(cfg.DiscordAppID)
	var reading sync.WaitGroup
	reading.Add(1)
	go func() {
		defer reading.Done()
		suwayomi.Run(ctx, cfg)
	}()
	defer reading.Wait() // so its last reading session is recorded before exit

	if !discord.Enabled() {
		discord.ApplyActivity(cfg.DiscordAppID, mgr, nil)
	}

	defer statsViewerEnd("app-exit")
	for ctx.Err() == nil {
		wrapped.Tick(ctx)
		if partyViewing() {
			partyApplyViewerPresence(ctx, cfg, mgr)
			util.Sleep(ctx, 500*time.Millisecond)
			continue
		}
		statsViewerEnd("party-left")
		viewerThemesShowing(ctx, "", relay.State{})
		conn, err := npipe.DialTimeout(cfg.MpvPipe, 2*time.Second)
		if err != nil {
			discord.ApplyActivity(cfg.DiscordAppID, mgr, nil)
			traySetIdle()
			util.Sleep(ctx, 1500*time.Millisecond)
			continue
		}

		runLoop(ctx, cfg, mpv.NewClient(conn), mgr)
		traySetIdle()
		util.Sleep(ctx, time.Second)
	}
}

// resolveAniList finds the AniList entry for a file, honouring a manual
// override for the series. Rate-limit errors are returned as-is so the
// caller can back off and retry.
// method reports how the match was made: "manual" (a saved "Select correct
// anime" choice) or "auto".
func resolveAniList(ctx context.Context, seriesKey, title string, wantYear, wantSeason int, ua string) (name, cover string, id, totalEps int, method string, err error) {
	if mid := config.Overrides.Get(seriesKey); mid > 0 {
		m, err := anilist.MediaByID(ctx, mid, ua)
		if err == nil {
			return anilist.MediaTitle(m), m.CoverImage.Large, m.ID, m.Episodes, "manual", nil
		}
		if errors.Is(err, anilist.ErrRateLimited) {
			return "", "", 0, 0, "manual", err
		}
	}
	name, cover, id, totalEps, err = anilist.Find(ctx, title, wantYear, wantSeason, ua)
	return name, cover, id, totalEps, "auto", err
}

// warnIfFiller shows a one-time message box if the episode is listed as
// filler on animefillerlist.com.
func warnIfFiller(aid int, aname string, epNum int, titles []string) {
	if !anime.MarkFillerWarned(aid, epNum) {
		return
	}
	c, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()

	fi, err := anime.GetFillerInfo(c, aid, titles)
	if err != nil {
		util.Log("filler: lookup failed: ", err.Error())
		return
	}
	if fi.FillerEps[epNum] {
		record.AniList(stats.KindFillerWarning, stats.AniListInfo{AniID: aid, Title: aname, Episode: epNum})
		msg := fmt.Sprintf("You are watching a filler episode:\n\n%s - episode %d\n\n(From animefillerlist.com)", aname, epNum)
		winapi.MessageBox("Koushin: Filler episode", msg, winapi.MBOK|winapi.MBIconInfo)
	}
}

func runLoop(ctx context.Context, cfg config.Config, player *mpv.Client, mgr *discord.Manager) {
	defer player.Close()

	cache := &presenceCache{}
	smooth := &discord.Progress{}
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
	record.Event(stats.Event{Kind: stats.KindMpvConnect})
	endWatch := func(reason string) {
		finishWatch(tracker.End(time.Now(), reason))
		record.DB.SetLiveWatch("mpv", nil)
	}
	defer func() {
		trayClearThemes()
		endWatch(endReason)
		record.Event(stats.Event{Kind: stats.KindMpvDisconnect, App: &stats.AppInfo{
			Sec: time.Since(connectedAt).Seconds(), Reason: endReason,
		}})
	}()

	setPresence := func(activity map[string]any) {
		discord.ApplyActivity(cfg.DiscordAppID, mgr, activity)
	}

	stopPlayback := func() {
		playing = false
		ready = false
		currentFileKey = ""
		smooth.Reset()
		cache.clear()
		clearTrackingState()
		trayClearThemes()
		setPresence(nil)
		traySetIdle()
	}

	// position returns the smoothed playback position. Until mpv reports a
	// duration the position is pinned to 0.
	position := func() (pos, dur float64, paused bool) {
		pos, dur, paused = smooth.Estimate()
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

		act := discord.BuildActivity(aname, episodeLabel, cover, cfg.SmallImage, anilist.URL(aniID), pos, dur, paused, rewatch)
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
	onNewFile := func(key string, st mpv.State) {
		trayThemesFor(key) // hides the previous file's OP/ED
		md := habari.Parse(key)
		title, ep := anime.PickEpisode(md, anime.FallbackTitleFrom(st))
		ep = anime.ApplyZeroBasedEpisodeFix(util.FirstNonEmpty(st.Path, st.FileName), key, ep)
		wantYear := anime.WantYearFrom(md, key, st.MediaTitle)
		wantSeason := anime.WantSeasonFrom(key, title, st.MediaTitle)
		seriesKey := anime.SeriesKeyForOverride(key, title, st.MediaTitle, wantYear, wantSeason)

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

			if aerr == nil || !errors.Is(aerr, anilist.ErrRateLimited) || totalWait >= maxWait || ctx.Err() != nil {
				break
			}
			wait = min(wait, maxWait-totalWait)
			traySetResolving(title, ep, wait, attempt)
			util.Sleep(ctx, wait)
			totalWait += wait
		}

		if aerr != nil {
			util.Log("AniList lookup failed: ", aerr.Error())
			aname, cover, aid, totalEps = title, "", 0, 0
			method = "failed"
		}
		if strings.TrimSpace(ep) == "" && totalEps == 1 {
			ep = "1"
		}
		record.AniList(stats.KindAniListMatch, stats.AniListInfo{
			AniID: aid, Title: util.FirstNonEmpty(aname, title), Method: method,
			Error: record.ErrorClass(aerr), WaitSec: totalWait.Seconds(),
		})

		rewatch := anilist.IsRewatching(ctx, aid)
		source := "local"
		if strings.Contains(st.Path, "://") {
			source = "stream"
		}
		tracker.SetMeta(key, stats.Meta{
			AniID: aid, Title: aname, ParsedTitle: title, Episode: ep, EpTitle: md.EpisodeTitle,
			TotalEps: totalEps, Season: wantSeason, Year: wantYear,
			Group: md.ReleaseGroup, Resolution: md.VideoResolution,
			FileName: filepath.Base(util.FirstNonEmpty(st.FileName, st.MediaTitle)), Source: source,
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

		if config.Store.WarnFillerOn() && aid > 0 {
			if epNum, err := strconv.Atoi(strings.TrimSpace(ep)); err == nil && epNum > 0 {
				titles := []string{aname, strings.TrimSpace(title), strings.TrimSpace(key), strings.TrimSpace(st.MediaTitle)}
				go warnIfFiller(aid, aname, epNum, titles)
			}
		}
	}

	// syncProgressIfDue updates AniList once an episode is ~80% watched.
	syncProgressIfDue := func(st mpv.State) {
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

		if !anilist.TrackingEnabled() {
			return
		}
		config.Store.Mu.RLock()
		tok, uid := config.Store.AccessToken, config.Store.UserID
		config.Store.Mu.RUnlock()
		c, cancel := context.WithTimeout(ctx, 8*time.Second)
		defer cancel()
		res, err := anilist.SyncProgress(c, tok, uid, aid, epNum, totalEps)
		if err != nil {
			util.Log("AniList sync error: ", err.Error())
		} else {
			tracker.MarkSynced()
		}
		record.AniList(stats.KindAniListSync, res.StatsInfo(uid, aid, epNum, totalEps, "auto", err))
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
			viewerThemesShowing(ctx, "", relay.State{})
			st, err := player.State()
			if err != nil {
				partyPublishIdle()
				stopPlayback()
				switch {
				case errors.Is(err, mpv.ErrNoFile) && player.Alive():
					endWatch("idle")
					continue // mpv is open but idle
				case errors.Is(err, mpv.ErrNoFile), mpv.IsPipeGone(err):
					util.Log("mpv: connection closed, reconnecting")
				default:
					util.Log("mpv: ", err.Error())
				}
				endReason = "mpv-closed"
				return
			}

			playing = true
			if st.Duration > 0 {
				ready = true
			}
			smooth.UpdateFromMPV(st.TimePos, st.Duration, st.Pause)
			lastMpvUpdateAt = time.Now()

			key := util.FirstNonEmpty(st.FileName, st.MediaTitle)
			// mpv's idle screen reports its own name as the title.
			lowerKey := strings.ToLower(strings.TrimSpace(key))
			idleScreen := lowerKey == "mpv" || strings.HasPrefix(lowerKey, "mpv v")
			if key != "" && !idleScreen {
				now := time.Now()
				finishWatch(tracker.Observe(stats.Obs{Now: now, Key: key, Pos: st.TimePos, Dur: st.Duration, Speed: st.Speed, Paused: st.Pause}))
				tracker.SetContext(currentPartyRole(), discord.Enabled())
				if st.FileInfoGen != infoGen {
					infoGen = st.FileInfoGen
					tracker.SetFileInfo(key, st.FileInfo)
				}
				if tkey, refs, ok := takeThemes(&themesSeen); ok && tkey == key {
					tracker.SetThemes(key, refs)
				}
				if now.Sub(liveAt) >= record.LiveEvery {
					liveAt = now
					record.DB.SetLiveWatch("mpv", tracker.Live())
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
