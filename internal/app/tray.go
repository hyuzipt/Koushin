package app

import (
	"context"
	"errors"
	"fmt"
	"os"
	"os/signal"
	"strings"
	"sync"
	"syscall"
	"time"

	"github.com/getlantern/systray"

	"koushin/assets"
	"koushin/internal/anilist"
	"koushin/internal/anime"
	"koushin/internal/config"
	"koushin/internal/discord"
	"koushin/internal/record"
	"koushin/internal/stats"
	"koushin/internal/util"
	"koushin/internal/winapi"
	"koushin/internal/wrapped"
)

const trayTitleBase = "Koushin"

var (
	menuDiscordRPC    *systray.MenuItem
	menuToggleProfile *systray.MenuItem
	menuAniList       *systray.MenuItem // "Sign in to AniList…" / "Sign out of @user"
	menuCorrectAnime  *systray.MenuItem
	menuAniListTrack  *systray.MenuItem
	menuFillerWarn    *systray.MenuItem
	menuSuwayomi      *systray.MenuItem
	menuRunOnStartup  *systray.MenuItem
	menuCheckUpdate   *systray.MenuItem
	menuQuit          *systray.MenuItem

	loginCancelMu   sync.Mutex
	loginCancelFunc context.CancelFunc // non-nil while an AniList login is in progress
	loginGen        int                // identifies the current login attempt
)

// trackState describes the file currently being tracked. It is read by the
// "Select correct anime…" flow.
type trackState struct {
	mu           sync.RWMutex
	Active       bool
	SeriesKey    string
	ParsedTitle  string
	MediaTitle   string
	WantYear     int
	WantSeason   int
	LastFileKey  string
	LastAniID    int
	LastTotalEps int
	LastTitle    string // resolved AniList title, shown in the selector
	LastCover    string
}

var curTrack trackState

func setTrayIcon() {
	if len(assets.Icon) > 0 {
		systray.SetIcon(assets.Icon)
		return
	}
	if b, err := os.ReadFile("koushin.ico"); err == nil {
		systray.SetIcon(b)
	}
}

func setChecked(item *systray.MenuItem, on bool) {
	if item == nil {
		return
	}
	if on {
		item.Check()
	} else {
		item.Uncheck()
	}
}

func setEnabled(item *systray.MenuItem, on bool) {
	if item == nil {
		return
	}
	if on {
		item.Enable()
	} else {
		item.Disable()
	}
}

func setCorrectionMenuActive(active bool) {
	setEnabled(menuCorrectAnime, active)
}

func clearTrackingState() {
	curTrack.mu.Lock()
	curTrack.Active = false
	curTrack.SeriesKey = ""
	curTrack.ParsedTitle = ""
	curTrack.MediaTitle = ""
	curTrack.WantYear = 0
	curTrack.WantSeason = 0
	curTrack.LastFileKey = ""
	curTrack.LastAniID = 0
	curTrack.LastTotalEps = 0
	curTrack.LastTitle = ""
	curTrack.LastCover = ""
	curTrack.mu.Unlock()
	setCorrectionMenuActive(false)
}

var tooltip struct {
	sync.Mutex
	text string
}

// setTooltip changes the tray tooltip only when the text actually changes
// (the playback loop refreshes it on every poll).
func setTooltip(text string) {
	tooltip.Lock()
	defer tooltip.Unlock()
	if text == tooltip.text {
		return
	}
	tooltip.text = text
	systray.SetTooltip(text)
}

func traySetIdle() {
	setTooltip(trayTitleBase)
}

func traySetWatching(name, ep string, percent int, totalEps int) {
	name = strings.TrimSpace(name)
	ep = strings.TrimSpace(ep)
	if name == "" {
		setTooltip(trayTitleBase)
		return
	}

	epPart := ""
	if ep != "" {
		if totalEps > 0 {
			epPart = fmt.Sprintf(" · Ep %s/%d", ep, totalEps)
		} else {
			epPart = fmt.Sprintf(" · Ep %s/??", ep)
		}
	}
	pctPart := ""
	if percent >= 0 {
		pctPart = fmt.Sprintf(" · %d%%", percent)
	}
	setTooltip(name + epPart + pctPart)
}

func traySetResolving(name, ep string, wait time.Duration, attempt int) {
	base := util.FirstNonEmpty(strings.TrimSpace(name), trayTitleBase)
	epPart := ""
	if ep = strings.TrimSpace(ep); ep != "" {
		epPart = " · Ep " + ep + "/??"
	}
	setTooltip(fmt.Sprintf("%s%s · AniList rate limited, retrying in %ds (try %d)", base, epPart, int(wait.Seconds()), attempt))
}

func loginInProgress() bool {
	loginCancelMu.Lock()
	defer loginCancelMu.Unlock()
	return loginCancelFunc != nil
}

// refreshAuthMenu syncs every menu item with the stored settings.
func refreshAuthMenu() {
	config.Store.Mu.RLock()
	signedIn := config.Store.AccessToken != ""
	username := config.Store.Username
	showAni := config.Store.ShowAniProfile
	rpcOn := config.Store.DiscordRPC
	trackOn := config.Store.AniListTracking
	warnFiller := config.Store.WarnFiller
	config.Store.Mu.RUnlock()

	setChecked(menuDiscordRPC, rpcOn)
	setChecked(menuFillerWarn, warnFiller)
	setChecked(menuSuwayomi, config.Store.SuwayomiOn())
	setChecked(menuAniListTrack, trackOn)
	setEnabled(menuAniListTrack, signedIn)
	setChecked(menuToggleProfile, signedIn && showAni)
	setEnabled(menuToggleProfile, signedIn && rpcOn)

	// While logging in, the item reads "Cancel login…"; leave it alone.
	if menuAniList == nil || loginInProgress() {
		return
	}
	if signedIn {
		title := "Sign out of AniList"
		if username != "" {
			title = "Sign out of @" + username
		}
		menuAniList.SetTitle(title)
		menuAniList.SetTooltip("Forget the saved AniList token on this device")
	} else {
		menuAniList.SetTitle("Sign in to AniList…")
		menuAniList.SetTooltip("Authenticate this device with AniList")
	}
	menuAniList.Enable()
}

// onAniListClicked signs in, signs out, or cancels a pending login.
func onAniListClicked(ctx context.Context) {
	loginCancelMu.Lock()
	if loginCancelFunc != nil {
		loginCancelFunc()
		loginCancelFunc = nil
		loginCancelMu.Unlock()
		refreshAuthMenu()
		return
	}
	loginCancelMu.Unlock()

	config.Store.Mu.RLock()
	signedIn := config.Store.AccessToken != ""
	config.Store.Mu.RUnlock()
	if signedIn {
		config.Store.Mu.RLock()
		uid := config.Store.UserID
		config.Store.Mu.RUnlock()
		record.AniList(stats.KindAniListLogout, stats.AniListInfo{UserID: uid})
		config.Store.ClearAniList()
		refreshAuthMenu()
		return
	}

	loginCtx, loginCancel := context.WithCancel(ctx)
	loginCancelMu.Lock()
	loginCancelFunc = loginCancel
	loginGen++
	gen := loginGen
	loginCancelMu.Unlock()
	menuAniList.SetTitle("Cancel login…")

	go func() {
		err := anilist.Login(loginCtx)
		loginCancel()

		loginCancelMu.Lock()
		if loginGen == gen { // a newer attempt may have started after a cancel
			loginCancelFunc = nil
		}
		loginCancelMu.Unlock()

		switch {
		case errors.Is(err, context.Canceled):
			util.Log("AniList login cancelled by user")
		case err != nil:
			util.Log("AniList login failed: ", err.Error())
		}
		config.Store.Load()
		if err == nil {
			config.Store.Mu.RLock()
			uid := config.Store.UserID
			config.Store.Mu.RUnlock()
			record.AniList(stats.KindAniListLogin, stats.AniListInfo{UserID: uid})
		}
		refreshAuthMenu()
	}()
}

func onCorrectAnimeClicked() {
	curTrack.mu.RLock()
	active := curTrack.Active
	seriesKey := curTrack.SeriesKey
	query := anime.CleanTitleForSearch(util.FirstNonEmpty(curTrack.ParsedTitle, curTrack.MediaTitle))
	file := curTrack.LastFileKey
	sel := anilist.Selector{
		Query:        query,
		File:         file,
		CurrentID:    curTrack.LastAniID,
		CurrentTitle: curTrack.LastTitle,
		CurrentCover: curTrack.LastCover,
	}
	curTrack.mu.RUnlock()
	if !active || seriesKey == "" {
		return
	}

	go func() {
		record.Feature("select-anime")
		err := anilist.StartSelector(sel, config.Load().UserAgent, func(id int) {
			record.AniList(stats.KindAniListFix, stats.AniListInfo{FromID: sel.CurrentID, AniID: id, Title: sel.Query})
			config.Overrides.Set(seriesKey, id)
			select {
			case resolveCh <- resolveRequest{SeriesKey: seriesKey, MediaID: id}:
			default:
			}
		})
		if err != nil {
			util.Log("selector: ", err.Error())
		}
	}()
}

func onReadyTray(ctx context.Context, cancel context.CancelFunc) {
	setTrayIcon()
	setTooltip(trayTitleBase)

	config.Store.Mu.RLock()
	rpcOn, showAni, trackOn := config.Store.DiscordRPC, config.Store.ShowAniProfile, config.Store.AniListTracking
	warnFiller, runOnStartup := config.Store.WarnFiller, config.Store.RunOnStartup
	config.Store.Mu.RUnlock()

	wrapped.AddMenu(ctx) // "Koushin Wrapped <year>": hidden until that year's Wrapped is ready
	menuDiscordRPC = systray.AddMenuItemCheckbox("Enable Discord Rich Presence",
		"Toggle Discord Rich Presence updates (tray + AniList still work)", rpcOn)
	menuToggleProfile = systray.AddMenuItemCheckbox("Show AniList profile in Discord RPC",
		"Toggle AniList profile small icon", showAni)
	systray.AddSeparator()

	menuAniList = systray.AddMenuItem("Sign in to AniList…", "Authenticate this device with AniList")
	menuCorrectAnime = systray.AddMenuItem("Select correct anime…", "Manually select the AniList anime for the current file")
	menuCorrectAnime.Disable()
	menuAniListTrack = systray.AddMenuItemCheckbox("Enable AniList tracking",
		"Toggle whether Koushin updates your AniList progress while watching", trackOn)
	menuFillerWarn = systray.AddMenuItemCheckbox("Warn for filler episodes",
		"Show a warning when watching filler episodes (when available)", warnFiller)
	menuSuwayomi = systray.AddMenuItemCheckbox("Show manga from Suwayomi",
		"Show the manga you're reading in Suwayomi on Discord", config.Store.SuwayomiOn())
	systray.AddSeparator()

	addThemeMenu() // OP/ED of the episode playing; hidden otherwise
	addPartyMenu(ctx)

	menuRunOnStartup = systray.AddMenuItemCheckbox("Run on Windows startup",
		"Automatically start Koushin when you sign in to Windows", runOnStartup)
	systray.AddSeparator()

	menuCheckUpdate = systray.AddMenuItem("Check for updates…", "Check if a newer Koushin version is available")
	systray.AddSeparator()
	menuQuit = systray.AddMenuItem("Quit", "Exit Koushin")

	refreshAuthMenu()
	go anilist.RefreshViewer(ctx, refreshAuthMenu)

	// Invite links: from later launches, and from this launch's own argument.
	if instanceListener != nil {
		go serveInstanceMessages(ctx, instanceListener)
	}
	if startupLink != "" {
		go handleDeepLink(ctx, startupLink)
	}

	go func() {
		for {
			select {
			case <-menuDiscordRPC.ClickedCh:
				rpcOn := config.Store.Toggle(&config.Store.DiscordRPC)
				record.Setting("discord_rpc", rpcOn)
				if !rpcOn {
					// Clear the activity right away instead of waiting for the next tick.
					go func() {
						appID := config.Load().DiscordAppID
						m := &discord.Manager{}
						m.SetActivity(appID, nil)
						m.Close(appID)
					}()
				}
				refreshAuthMenu()

			case <-menuToggleProfile.ClickedCh:
				config.Store.Mu.RLock()
				allowed := config.Store.AccessToken != "" && config.Store.DiscordRPC
				config.Store.Mu.RUnlock()
				if allowed {
					record.Setting("show_profile", config.Store.Toggle(&config.Store.ShowAniProfile))
				}
				refreshAuthMenu()

			case <-menuAniList.ClickedCh:
				onAniListClicked(ctx)

			case <-menuCorrectAnime.ClickedCh:
				onCorrectAnimeClicked()

			case <-menuAniListTrack.ClickedCh:
				record.Setting("anilist_tracking", config.Store.Toggle(&config.Store.AniListTracking))
				refreshAuthMenu()

			case <-menuFillerWarn.ClickedCh:
				record.Setting("warn_filler", config.Store.Toggle(&config.Store.WarnFiller))
				refreshAuthMenu()

			case <-menuSuwayomi.ClickedCh:
				record.Setting("suwayomi", config.Store.Toggle(&config.Store.SuwayomiEnabled))
				refreshAuthMenu()

			case <-menuRunOnStartup.ClickedCh:
				on := config.Store.Toggle(&config.Store.RunOnStartup)
				record.Setting("run_on_startup", on)
				setChecked(menuRunOnStartup, on)
				if err := winapi.SetRunOnStartup(on); err != nil {
					util.Log("startup: failed to update HKCU Run entry: ", err.Error())
					winapi.MessageBox("Koushin: Startup setting failed", "Could not update Windows startup setting:\n\n"+err.Error(), winapi.MBOK|winapi.MBIconError)
				}

			case <-menuCheckUpdate.ClickedCh:
				go func() {
					c, cancel2 := context.WithTimeout(ctx, 30*time.Second)
					defer cancel2()
					checkForUpdatesInteractive(c, true)
				}()

			case <-menuQuit.ClickedCh:
				loginCancelMu.Lock()
				if loginCancelFunc != nil {
					loginCancelFunc()
					loginCancelFunc = nil
				}
				loginCancelMu.Unlock()
				cancel()
				return

			case <-ctx.Done():
				return
			}
		}
	}()

	// Check for updates shortly after startup.
	go func() {
		util.Sleep(ctx, 5*time.Second)
		if ctx.Err() != nil {
			return
		}
		c, cancel := context.WithTimeout(ctx, 30*time.Second)
		defer cancel()
		checkForUpdatesInteractive(c, false)
	}()
}

func runWithTray(mainfn func(context.Context), onExit func()) {
	ctx, cancel := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	mainDone := make(chan struct{})
	systray.Run(func() {
		onReadyTray(ctx, cancel)

		go func() {
			defer close(mainDone)
			defer cancel()
			mainfn(ctx)
		}()

		go func() {
			<-ctx.Done()
			systray.Quit()
		}()
	}, func() {
		// Let the playback loop finish (it records the last session), but
		// never hold up quitting for long.
		select {
		case <-mainDone:
		case <-time.After(3 * time.Second):
		}
		if onExit != nil {
			onExit()
		}
	})
}
