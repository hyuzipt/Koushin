package winapi

// Native Windows API helpers.
//
// Koushin used to call PowerShell (Start Menu shortcut), rundll32 (opening
// links) and clip.exe (clipboard). Hidden script and helper processes like
// those are exactly what antivirus heuristics look for, so everything here
// talks to Windows directly instead and never starts another program.

import (
	"errors"
	"fmt"
	"runtime"
	"strings"
	"syscall"
	"time"
	"unsafe"

	"golang.org/x/sys/windows"

	"koushin/internal/util"
)

var (
	modole32             = windows.NewLazySystemDLL("ole32.dll")
	procCoCreateInstance = modole32.NewProc("CoCreateInstance")

	moduser32            = windows.NewLazySystemDLL("user32.dll")
	procOpenClipboard    = moduser32.NewProc("OpenClipboard")
	procCloseClipboard   = moduser32.NewProc("CloseClipboard")
	procEmptyClipboard   = moduser32.NewProc("EmptyClipboard")
	procSetClipboardData = moduser32.NewProc("SetClipboardData")

	modkernel32      = windows.NewLazySystemDLL("kernel32.dll")
	procGlobalAlloc  = modkernel32.NewProc("GlobalAlloc")
	procGlobalFree   = modkernel32.NewProc("GlobalFree")
	procGlobalLock   = modkernel32.NewProc("GlobalLock")
	procGlobalUnlock = modkernel32.NewProc("GlobalUnlock")
)

const (
	sFalse           = 1          // HRESULT: COM already initialized on this thread
	rpcEChangedMode  = 0x80010106 // HRESULT: initialized with another threading model
	clsctxInproc     = 0x1
	cfUnicodeText    = 13
	gmemMoveable     = 0x0002
	shellLinkSetDesc = 7  // IShellLinkW::SetDescription
	shellLinkSetDir  = 9  // IShellLinkW::SetWorkingDirectory
	shellLinkSetIcon = 17 // IShellLinkW::SetIconLocation
	shellLinkSetPath = 20 // IShellLinkW::SetPath
	persistFileSave  = 6  // IPersistFile::Save
	comQueryIface    = 0  // IUnknown::QueryInterface
	comRelease       = 2  // IUnknown::Release
)

var (
	clsidShellLink  = windows.GUID{Data1: 0x00021401, Data4: [8]byte{0xC0, 0, 0, 0, 0, 0, 0, 0x46}}
	iidIShellLinkW  = windows.GUID{Data1: 0x000214F9, Data4: [8]byte{0xC0, 0, 0, 0, 0, 0, 0, 0x46}}
	iidIPersistFile = windows.GUID{Data1: 0x0000010B, Data4: [8]byte{0xC0, 0, 0, 0, 0, 0, 0, 0x46}}
)

// withCOM runs f on its own OS thread with COM initialized (single-threaded
// apartment, as the shell APIs expect).
func withCOM(f func() error) error {
	done := make(chan error, 1)
	go func() {
		// The thread is never unlocked: it simply ends with the goroutine,
		// so no COM state leaks into other goroutines.
		runtime.LockOSThread()
		err := windows.CoInitializeEx(0, windows.COINIT_APARTMENTTHREADED|windows.COINIT_DISABLE_OLE1DDE)
		var code uint32 // the HRESULT is 32 bits; ignore anything above
		if e, ok := err.(syscall.Errno); ok {
			code = uint32(e)
		}
		switch {
		case err == nil || code == sFalse:
			defer windows.CoUninitialize()
		case code == rpcEChangedMode:
			// Usable as it is; this thread didn't initialize it.
		default:
			done <- fmt.Errorf("CoInitializeEx: %w", err)
			return
		}
		done <- f()
	}()
	return <-done
}

func hresultErr(what string, hr uintptr) error {
	if int32(hr) >= 0 {
		return nil
	}
	return fmt.Errorf("%s: HRESULT 0x%08X", what, uint32(hr))
}

// comCall calls method number `method` of the COM object obj.
func comCall(obj unsafe.Pointer, method int, args ...uintptr) uintptr {
	vtbl := *(**[32]uintptr)(obj)
	r, _, _ := syscall.SyscallN(vtbl[method], append([]uintptr{uintptr(obj)}, args...)...)
	return r
}

// createShortcut writes a .lnk file with the shell's own IShellLink object.
func createShortcut(lnkPath, target, workDir, description string) error {
	return withCOM(func() error {
		var link unsafe.Pointer
		hr, _, _ := procCoCreateInstance.Call(
			uintptr(unsafe.Pointer(&clsidShellLink)), 0, clsctxInproc,
			uintptr(unsafe.Pointer(&iidIShellLinkW)), uintptr(unsafe.Pointer(&link)))
		if err := hresultErr("create ShellLink", hr); err != nil {
			return err
		}
		if link == nil {
			return errors.New("create ShellLink: no object")
		}
		defer comCall(link, comRelease)

		setString := func(what string, method int, value string, extra ...uintptr) error {
			p, err := windows.UTF16PtrFromString(value)
			if err != nil {
				return err
			}
			hr := comCall(link, method, append([]uintptr{uintptr(unsafe.Pointer(p))}, extra...)...)
			runtime.KeepAlive(p)
			return hresultErr(what, hr)
		}
		if err := setString("SetPath", shellLinkSetPath, target); err != nil {
			return err
		}
		if err := setString("SetWorkingDirectory", shellLinkSetDir, workDir); err != nil {
			return err
		}
		if err := setString("SetDescription", shellLinkSetDesc, description); err != nil {
			return err
		}
		if err := setString("SetIconLocation", shellLinkSetIcon, target, 0); err != nil {
			return err
		}

		var file unsafe.Pointer
		hr = comCall(link, comQueryIface, uintptr(unsafe.Pointer(&iidIPersistFile)), uintptr(unsafe.Pointer(&file)))
		if err := hresultErr("get IPersistFile", hr); err != nil {
			return err
		}
		if file == nil {
			return errors.New("get IPersistFile: no object")
		}
		defer comCall(file, comRelease)

		p, err := windows.UTF16PtrFromString(lnkPath)
		if err != nil {
			return err
		}
		hr = comCall(file, persistFileSave, uintptr(unsafe.Pointer(p)), 1)
		runtime.KeepAlive(p)
		return hresultErr("save shortcut", hr)
	})
}

// OpenBrowser opens a web address in the default browser.
func OpenBrowser(u string) {
	lower := strings.ToLower(u)
	if !strings.HasPrefix(lower, "https://") && !strings.HasPrefix(lower, "http://") {
		util.Log("browser: refusing to open non-web address")
		return
	}
	go func() {
		err := withCOM(func() error {
			verb, _ := windows.UTF16PtrFromString("open")
			file, err := windows.UTF16PtrFromString(u)
			if err != nil {
				return err
			}
			err = windows.ShellExecute(0, verb, file, nil, nil, windows.SW_SHOWNORMAL)
			runtime.KeepAlive(verb)
			runtime.KeepAlive(file)
			return err
		})
		if err != nil {
			util.Log("browser: could not open link: ", err.Error())
		}
	}()
}

// CopyToClipboard puts text on the Windows clipboard.
func CopyToClipboard(text string) error {
	u16, err := windows.UTF16FromString(text)
	if err != nil {
		return err
	}
	done := make(chan error, 1)
	go func() {
		// The clipboard belongs to the thread that opened it.
		runtime.LockOSThread()
		defer runtime.UnlockOSThread()
		done <- setClipboardText(u16)
	}()
	return <-done
}

func setClipboardText(u16 []uint16) error {
	opened := false
	for i := 0; i < 10; i++ { // another app may hold it for a moment
		if r, _, _ := procOpenClipboard.Call(0); r != 0 {
			opened = true
			break
		}
		time.Sleep(25 * time.Millisecond)
	}
	if !opened {
		return errors.New("the clipboard is busy")
	}
	defer procCloseClipboard.Call()

	if r, _, e := procEmptyClipboard.Call(); r == 0 {
		return fmt.Errorf("EmptyClipboard: %v", e)
	}
	h, _, e := procGlobalAlloc.Call(gmemMoveable, uintptr(len(u16)*2))
	if h == 0 {
		return fmt.Errorf("GlobalAlloc: %v", e)
	}
	p, _, e := procGlobalLock.Call(h)
	if p == 0 {
		procGlobalFree.Call(h)
		return fmt.Errorf("GlobalLock: %v", e)
	}
	mem := *(*unsafe.Pointer)(unsafe.Pointer(&p))
	copy(unsafe.Slice((*uint16)(mem), len(u16)), u16)
	procGlobalUnlock.Call(h)

	if r, _, e := procSetClipboardData.Call(cfUnicodeText, h); r == 0 {
		procGlobalFree.Call(h)
		return fmt.Errorf("SetClipboardData: %v", e)
	}
	return nil // the clipboard owns the memory now
}
