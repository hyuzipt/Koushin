package util

// util.go: the log file and small helpers used everywhere.

import (
	"context"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"runtime/debug"
	"strings"
	"time"
)

func logPath() string {
	return filepath.Join(AppDataDir(), "koushin.log")
}

// Log writes one line (the parts joined together) to koushin.log.
func Log(parts ...string) {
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

// RotateLog keeps the log from growing forever: once it passes maxLogSize it
// becomes koushin.log.1 (replacing the previous one) and a new log starts.
func RotateLog() {
	p := logPath()
	if st, err := os.Stat(p); err == nil && st.Size() > maxLogSize {
		_ = os.Rename(p, p+".1")
	}
}

func LogPanic(where string) {
	if r := recover(); r != nil {
		Log("panic in "+where+": ", fmt.Sprint(r))
		Log(string(debug.Stack()))
	}
}

func FileExists(path string) bool {
	if strings.TrimSpace(path) == "" {
		return false
	}
	_, err := os.Stat(path)
	return err == nil
}

func FirstNonEmpty(vals ...string) string {
	for _, v := range vals {
		if strings.TrimSpace(v) != "" {
			return v
		}
	}
	return ""
}

func AppDataDir() string {
	base, _ := os.UserConfigDir()
	if base == "" {
		base = filepath.Join(os.TempDir(), "Koushin")
	} else {
		base = filepath.Join(base, "Koushin")
	}
	_ = os.MkdirAll(base, 0700)
	return base
}

// Sleep sleeps for d or until ctx is cancelled, whichever comes first.
func Sleep(ctx context.Context, d time.Duration) {
	t := time.NewTimer(d)
	defer t.Stop()
	select {
	case <-ctx.Done():
	case <-t.C:
	}
}

func RandBase64URL(n int) string {
	if n <= 0 {
		n = 32
	}
	b := make([]byte, n)
	if _, err := rand.Read(b); err != nil {
		return fmt.Sprintf("%d", time.Now().UnixNano())
	}
	return base64.RawURLEncoding.EncodeToString(b)
}

func WriteJSON(w http.ResponseWriter, status int, v any) {
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(v)
}
