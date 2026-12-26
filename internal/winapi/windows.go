package winapi

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"syscall"
	"unsafe"

	"golang.org/x/sys/windows/registry"

	"koushin/internal/util"
)

const windowsRunKeyPath = `Software\Microsoft\Windows\CurrentVersion\Run`

const windowsRunValueName = "Koushin"

// AutostartFlag marks launches from "Run on Windows startup" (for statistics).
const AutostartFlag = "--autostart"

func SetRunOnStartup(enabled bool) error {
	k, _, err := registry.CreateKey(registry.CURRENT_USER, windowsRunKeyPath, registry.QUERY_VALUE|registry.SET_VALUE)
	if err != nil {
		return err
	}
	defer k.Close()

	if !enabled {
		err := k.DeleteValue(windowsRunValueName)
		if errors.Is(err, registry.ErrNotExist) {
			return nil
		}
		return err
	}

	exe, err := os.Executable()
	if err != nil {
		return err
	}
	exe, err = filepath.Abs(exe)
	if err != nil {
		return err
	}
	cmd := "\"" + exe + "\" " + AutostartFlag
	return setStringIfChanged(k, windowsRunValueName, cmd)
}

func startMenuShortcutPath() (string, error) {
	base, err := os.UserConfigDir()
	if err != nil || strings.TrimSpace(base) == "" {
		base = strings.TrimSpace(os.Getenv("APPDATA"))
	}
	if base == "" {
		return "", errors.New("could not determine AppData directory")
	}
	return filepath.Join(base, "Microsoft", "Windows", "Start Menu", "Programs", "Koushin", "Koushin.lnk"), nil
}

func EnsureStartMenuShortcut() error {
	lnkPath, err := startMenuShortcutPath()
	if err != nil {
		return err
	}
	if util.FileExists(lnkPath) {
		return nil
	}

	exe, err := os.Executable()
	if err != nil {
		return err
	}
	exe, err = filepath.Abs(exe)
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(lnkPath), 0700); err != nil {
		return err
	}
	if err := createShortcut(lnkPath, exe, filepath.Dir(exe), "Koushin"); err != nil {
		return fmt.Errorf("create start menu shortcut: %w", err)
	}
	return nil
}

var (
	user32          = syscall.NewLazyDLL("user32.dll")
	procMessageBoxW = user32.NewProc("MessageBoxW")
)

const (
	MBOK           = 0x00000000
	mbOKCancel     = 0x00000001
	MBYesNo        = 0x00000004
	MBIconInfo     = 0x00000040
	MBIconQuestion = 0x00000020
	MBIconError    = 0x00000010

	mbSystemModal   = 0x00001000
	mbSetForeground = 0x00010000
	mbTopMost       = 0x00040000

	idOK  = 1
	IDYes = 6
)

func MessageBox(title, text string, style uint32) int {
	style |= mbSetForeground | mbTopMost

	t, _ := syscall.UTF16PtrFromString(text)
	c, _ := syscall.UTF16PtrFromString(title)
	r, _, _ := procMessageBoxW.Call(
		0,
		uintptr(unsafe.Pointer(t)),
		uintptr(unsafe.Pointer(c)),
		uintptr(style),
	)
	return int(r)
}

// RegisterURLProtocol makes koushin:// links (watch party invites) open
// Koushin. It only touches the current user's registry and is refreshed on
// every start so it follows the exe if it moves.
func RegisterURLProtocol() error {
	exe, err := os.Executable()
	if err != nil {
		return err
	}
	if exe, err = filepath.Abs(exe); err != nil {
		return err
	}
	set := func(path, name, value string) error {
		k, _, err := registry.CreateKey(registry.CURRENT_USER, `Software\Classes\koushin`+path, registry.QUERY_VALUE|registry.SET_VALUE)
		if err != nil {
			return err
		}
		defer k.Close()
		return setStringIfChanged(k, name, value)
	}
	steps := []struct{ path, name, value string }{
		{``, ``, `URL:Koushin watch party`},
		{``, `URL Protocol`, ``},
		{`\DefaultIcon`, ``, `"` + exe + `",0`},
		{`\shell\open\command`, ``, `"` + exe + `" "%1"`},
	}
	for _, s := range steps {
		if err := set(s.path, s.name, s.value); err != nil {
			return err
		}
	}
	return nil
}

// setStringIfChanged writes a registry string only when it differs, so
// Koushin doesn't rewrite its registry entries on every start.
func setStringIfChanged(k registry.Key, name, value string) error {
	if cur, _, err := k.GetStringValue(name); err == nil && cur == value {
		return nil
	}
	return k.SetStringValue(name, value)
}
