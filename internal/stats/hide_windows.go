//go:build windows

package stats

import "syscall"

// hideDir marks the statistics folder hidden in Explorer. Only the folder is
// hidden: hidden *files* can make some overwrite operations fail on Windows.
func hideDir(p string) {
	ptr, err := syscall.UTF16PtrFromString(p)
	if err != nil {
		return
	}
	attrs, err := syscall.GetFileAttributes(ptr)
	if err != nil || attrs&syscall.FILE_ATTRIBUTE_HIDDEN != 0 {
		return
	}
	_ = syscall.SetFileAttributes(ptr, attrs|syscall.FILE_ATTRIBUTE_HIDDEN)
}
