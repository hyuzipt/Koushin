package main

import (
	"fmt"
	"os"
	"path/filepath"
	"runtime/debug"
	"strings"
	"time"
)

func logPath() string {
	return filepath.Join(appDataDir(), "koushin.log")
}

// logAppend writes one line (the parts joined together) to koushin.log.
func logAppend(parts ...string) {
	f, err := os.OpenFile(logPath(), os.O_CREATE|os.O_APPEND|os.O_WRONLY, 0600)
	if err != nil {
		return
	}
	defer f.Close()
	ts := time.Now().Format("2006-01-02 15:04:05")
	_, _ = f.WriteString(ts + " " + strings.Join(parts, "") + "\n")
}

// maxLogSize is the size at which koushin.log is rotated to koushin.log.1.
const maxLogSize = 1 << 20

// rotateLog keeps the log from growing forever: once it passes maxLogSize it
// becomes koushin.log.1 (replacing the previous one) and a new log starts.
func rotateLog() {
	p := logPath()
	if st, err := os.Stat(p); err == nil && st.Size() > maxLogSize {
		_ = os.Rename(p, p+".1")
	}
}

func logRecoveredPanic(where string) {
	if r := recover(); r != nil {
		logAppend("panic in "+where+": ", fmt.Sprint(r))
		logAppend(string(debug.Stack()))
	}
}

func fileExists(path string) bool {
	if strings.TrimSpace(path) == "" {
		return false
	}
	_, err := os.Stat(path)
	return err == nil
}

func firstNonEmpty(vals ...string) string {
	for _, v := range vals {
		if strings.TrimSpace(v) != "" {
			return v
		}
	}
	return ""
}
