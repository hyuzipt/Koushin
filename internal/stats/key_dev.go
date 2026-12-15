//go:build !release

package stats

// Development builds have no statistics key, so statistics are disabled.
// Release builds get the real key from key_release.go (go build -tags release).
const productionKeyHex = ""
