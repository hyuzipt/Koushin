//go:build !windows

package stats

// hideDir is a no-op outside Windows (the folder name starts with a dot).
func hideDir(string) {}
