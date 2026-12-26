package app

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"time"

	"koushin/internal/config"
	"koushin/internal/record"
	"koushin/internal/stats"
	"koushin/internal/util"
	"koushin/internal/winapi"
)

type ghRelease struct {
	TagName string         `json:"tag_name"`
	Assets  []releaseAsset `json:"assets"`
}

// releaseAsset is a file attached to a GitHub release.
type releaseAsset struct {
	Name               string `json:"name"`
	BrowserDownloadURL string `json:"browser_download_url"`
	Size               int64  `json:"size"`
	Digest             string `json:"digest"` // "sha256:<hex>", set by GitHub for assets
}

func normalizeVersion(s string) string {
	s = strings.TrimSpace(s)
	s = strings.TrimPrefix(s, "v")
	return s
}

// isNewerVersion reports whether latest is a higher version than current,
// comparing dot-separated numbers ("0.10.0" > "0.9.3"). Non-numeric parts
// (like "-beta") are ignored. If either version can't be parsed, any
// difference counts as newer, matching the previous behaviour.
func isNewerVersion(current, latest string) bool {
	parse := func(v string) ([]int, bool) {
		v = normalizeVersion(v)
		if i := strings.IndexAny(v, "-+ "); i >= 0 {
			v = v[:i]
		}
		var out []int
		for _, p := range strings.Split(v, ".") {
			n, err := strconv.Atoi(p)
			if err != nil {
				return nil, false
			}
			out = append(out, n)
		}
		return out, len(out) > 0
	}
	c, okC := parse(current)
	l, okL := parse(latest)
	if !okC || !okL {
		return normalizeVersion(current) != normalizeVersion(latest)
	}
	for i := 0; i < max(len(c), len(l)); i++ {
		var a, b int
		if i < len(c) {
			a = c[i]
		}
		if i < len(l) {
			b = l[i]
		}
		if a != b {
			return b > a
		}
	}
	return false
}

func fetchLatestRelease(ctx context.Context) (tag string, exe releaseAsset, err error) {
	apiURL := fmt.Sprintf("https://api.github.com/repos/%s/%s/releases/latest", config.GitHubOwner, config.GitHubRepo)

	req, _ := http.NewRequestWithContext(ctx, "GET", apiURL, nil)
	req.Header.Set("User-Agent", "koushin-updater")

	resp, err := config.HTTPClient.Do(req)
	if err != nil {
		return "", releaseAsset{}, err
	}
	defer resp.Body.Close()

	if resp.StatusCode != 200 {
		body, _ := io.ReadAll(io.LimitReader(resp.Body, 512))
		return "", releaseAsset{}, fmt.Errorf("GitHub latest release http %d: %s", resp.StatusCode, string(body))
	}

	var rel ghRelease
	if err := json.NewDecoder(resp.Body).Decode(&rel); err != nil {
		return "", releaseAsset{}, err
	}

	if rel.TagName == "" {
		return "", releaseAsset{}, errors.New("no tag_name in GitHub release")
	}

	found := false
	for _, a := range rel.Assets {
		if strings.EqualFold(a.Name, "Koushin.exe") {
			exe, found = a, true
			break
		}
	}
	if !found {
		for _, a := range rel.Assets {
			if strings.HasSuffix(strings.ToLower(a.Name), ".exe") {
				exe, found = a, true
				break
			}
		}
	}

	if !found || exe.BrowserDownloadURL == "" {
		return "", releaseAsset{}, errors.New("no .exe asset found in latest release")
	}
	return rel.TagName, exe, nil
}

// updatedFlag is passed to the new version after an update, so it waits for
// the old one to finish closing before it starts.
const updatedFlag = "--updated"

// maxUpdateSize guards against downloading something absurd.
const maxUpdateSize = 200 << 20

// performSelfUpdate downloads and checks the new version, then swaps it in
// place of the running exe. It returns a function that starts the new
// version (call it right before exiting) and one that puts the old version
// back if starting fails.
//
// No scripts or helper programs are involved: Windows lets a running exe be
// renamed (just not overwritten), so the current file is renamed to
// Koushin.exe.old and the new one takes its name. The new version deletes
// the .old file once it's running.
func performSelfUpdate(ctx context.Context, asset releaseAsset) (start func() error, err error) {
	exePath, err := os.Executable()
	if err != nil {
		return nil, fmt.Errorf("get exe path: %w", err)
	}
	if exePath, err = filepath.Abs(exePath); err != nil {
		return nil, fmt.Errorf("abs exe path: %w", err)
	}
	dir := filepath.Dir(exePath)
	newPath := exePath + ".new"
	oldPath := exePath + ".old"

	if err := downloadUpdate(ctx, asset, newPath); err != nil {
		return nil, err
	}

	// Clear an old leftover, then swap. If the leftover is still locked
	// (e.g. being scanned), use another name; cleanup removes both.
	if err := os.Remove(oldPath); err != nil && !errors.Is(err, os.ErrNotExist) {
		oldPath = fmt.Sprintf("%s.old-%d", exePath, time.Now().Unix())
	}
	if err := os.Rename(exePath, oldPath); err != nil {
		os.Remove(newPath)
		return nil, fmt.Errorf("move the current version aside: %w", err)
	}
	if err := os.Rename(newPath, exePath); err != nil {
		os.Remove(newPath)
		if rerr := os.Rename(oldPath, exePath); rerr != nil {
			util.Log("update: could not restore the previous version: ", rerr.Error())
		}
		if errors.Is(err, os.ErrNotExist) {
			return nil, errors.New("the downloaded update disappeared (an antivirus may have removed it)")
		}
		return nil, fmt.Errorf("put the new version in place: %w", err)
	}

	rollback := func() {
		os.Remove(exePath)
		if err := os.Rename(oldPath, exePath); err != nil {
			util.Log("update: could not restore the previous version: ", err.Error())
		}
	}
	start = func() error {
		cmd := exec.Command(exePath, updatedFlag)
		cmd.Dir = dir
		if err := cmd.Start(); err != nil {
			rollback()
			if errors.Is(err, os.ErrNotExist) {
				return errors.New("the new version disappeared before it could start (an antivirus may have removed it); the current version was kept")
			}
			return fmt.Errorf("start the new version: %w (the current version was kept)", err)
		}
		_ = cmd.Process.Release()
		return nil
	}
	return start, nil
}

// downloadUpdate saves the release exe to dest after checking it: the size
// GitHub reports, the SHA-256 digest GitHub publishes for the file (when
// present), and that it's a Windows program at all.
func downloadUpdate(ctx context.Context, asset releaseAsset, dest string) error {
	if asset.Size > maxUpdateSize {
		return fmt.Errorf("update file is unexpectedly large (%d bytes)", asset.Size)
	}
	var wantSum []byte
	if algo, hexSum, ok := strings.Cut(asset.Digest, ":"); ok && strings.EqualFold(algo, "sha256") {
		sum, err := hex.DecodeString(hexSum)
		if err != nil || len(sum) != sha256.Size {
			return errors.New("the release lists an invalid checksum")
		}
		wantSum = sum
	} else {
		util.Log("update: release has no SHA-256 digest; checking size only")
	}

	req, _ := http.NewRequestWithContext(ctx, "GET", asset.BrowserDownloadURL, nil)
	req.Header.Set("User-Agent", "koushin-updater")
	resp, err := config.HTTPClient.Do(req)
	if err != nil {
		return fmt.Errorf("download failed: %w", err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		body, _ := io.ReadAll(io.LimitReader(resp.Body, 512))
		return fmt.Errorf("download http %d: %s", resp.StatusCode, string(body))
	}

	tmp := dest + ".part"
	f, err := os.Create(tmp)
	if err != nil {
		return fmt.Errorf("create download file: %w", err)
	}
	h := sha256.New()
	n, err := io.Copy(io.MultiWriter(f, h), io.LimitReader(resp.Body, maxUpdateSize+1))
	if err == nil {
		err = f.Sync()
	}
	if cerr := f.Close(); err == nil {
		err = cerr
	}
	fail := func(e error) error {
		os.Remove(tmp)
		return e
	}
	if err != nil {
		return fail(fmt.Errorf("write update: %w", err))
	}
	if n > maxUpdateSize {
		return fail(errors.New("update file is unexpectedly large"))
	}
	if asset.Size > 0 && n != asset.Size {
		return fail(fmt.Errorf("download incomplete (%d of %d bytes)", n, asset.Size))
	}
	if wantSum != nil && !bytes.Equal(h.Sum(nil), wantSum) {
		return fail(errors.New("the downloaded file doesn't match the release checksum"))
	}
	if !isWindowsExe(tmp) {
		return fail(errors.New("the downloaded file isn't a Windows program"))
	}
	if err := os.Rename(tmp, dest); err != nil {
		return fail(fmt.Errorf("save update: %w", err))
	}
	return nil
}

func isWindowsExe(path string) bool {
	f, err := os.Open(path)
	if err != nil {
		return false
	}
	defer f.Close()
	var mz [2]byte
	_, err = io.ReadFull(f, mz[:])
	return err == nil && mz == [2]byte{'M', 'Z'}
}

// cleanupUpdateFiles removes files left over by updates: the previous
// version (Koushin.exe.old), unfinished downloads, and the files the old
// updater used (Koushin_new.exe, koushin_update.bat). The old version can
// take a moment to fully close after an update, so this retries briefly.
func cleanupUpdateFiles() {
	exePath, err := os.Executable()
	if err != nil {
		return
	}
	if exePath, err = filepath.Abs(exePath); err != nil {
		return
	}
	dir := filepath.Dir(exePath)
	files := []string{
		exePath + ".old",
		exePath + ".new",
		exePath + ".new.part",
		filepath.Join(dir, "Koushin_new.exe"),
		filepath.Join(dir, "Koushin_new.exe.part"),
		filepath.Join(dir, "koushin_update.bat"),
	}
	if extra, err := filepath.Glob(globEscape(exePath) + ".old-*"); err == nil {
		files = append(files, extra...)
	}
	go func() {
		for attempt := 0; attempt < 10; attempt++ {
			left := files[:0]
			for _, f := range files {
				if err := os.Remove(f); err != nil && !errors.Is(err, os.ErrNotExist) {
					left = append(left, f)
				}
			}
			if len(left) == 0 {
				return
			}
			files = left
			time.Sleep(3 * time.Second)
		}
		for _, f := range files {
			util.Log("update: could not remove leftover file ", filepath.Base(f))
		}
	}()
}

func checkForUpdatesInteractive(ctx context.Context, manual bool) {
	tag, asset, err := fetchLatestRelease(ctx)
	if err != nil {
		record.Update(stats.KindUpdateCheck, stats.UpdateInfo{Manual: manual, Result: "failed", From: config.Version})
		if manual {
			winapi.MessageBox("Koushin: Update check failed",
				"Could not check for updates:\n"+err.Error(),
				winapi.MBOK|winapi.MBIconError)
		}
		return
	}

	cur := normalizeVersion(config.Version)
	latest := normalizeVersion(tag)

	if !isNewerVersion(cur, latest) {
		record.Update(stats.KindUpdateCheck, stats.UpdateInfo{Manual: manual, Result: "current", From: cur, To: latest})
		if manual {
			winapi.MessageBox("Koushin",
				fmt.Sprintf("You are up to date.\nCurrent version: %s\nLatest version: %s", cur, latest),
				winapi.MBOK|winapi.MBIconInfo)
		}
		return
	}

	if menuCheckUpdate != nil {
		menuCheckUpdate.SetTitle("Update available (" + latest + ")…")
	}

	res := winapi.MessageBox("Koushin: Update available",
		fmt.Sprintf("A new version of Koushin is available.\n\nCurrent: %s\nLatest: %s\n\nUpdate now?", cur, latest),
		winapi.MBYesNo|winapi.MBIconQuestion)
	if res != winapi.IDYes {
		record.Update(stats.KindUpdateCheck, stats.UpdateInfo{Manual: manual, Result: "declined", From: cur, To: latest})
		return
	}
	record.Update(stats.KindUpdateCheck, stats.UpdateInfo{Manual: manual, Result: "available", From: cur, To: latest})

	uCtx, cancel := context.WithTimeout(ctx, 2*time.Minute)
	defer cancel()

	start, err := performSelfUpdate(uCtx, asset)
	if err != nil {
		util.Log("update: ", err.Error())
		winapi.MessageBox("Koushin: Update failed",
			"Failed to update:\n"+err.Error(),
			winapi.MBOK|winapi.MBIconError)
		return
	}

	winapi.MessageBox("Koushin: Updating",
		"Koushin will now close and restart with the updated version.",
		winapi.MBOK|winapi.MBIconInfo)

	if err := start(); err != nil {
		util.Log("update: ", err.Error())
		winapi.MessageBox("Koushin: Update failed",
			"Failed to update:\n"+err.Error(),
			winapi.MBOK|winapi.MBIconError)
		return
	}
	record.Update(stats.KindUpdateInstall, stats.UpdateInfo{Result: "installed", From: cur, To: latest})

	// The new version waits for this one to close. os.Exit skips the normal
	// shutdown, so close the statistics first.
	partyShutdown()
	record.Close()
	os.Exit(0)
}

// globEscape escapes the characters filepath.Glob treats specially, so a
// folder name like "Anime [2026]" is matched literally.
func globEscape(path string) string {
	r := strings.NewReplacer("[", "[[]", "*", "[*]", "?", "[?]")
	return r.Replace(path)
}
