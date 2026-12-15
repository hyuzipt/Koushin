package stats

import (
	"encoding/hex"
	"fmt"
	"strings"
)

// ---------------------------------------------------------------------------
// Statistics encryption key: the ONLY place the key is read.
//
// The production key is a developer-generated, random 256-bit key shared by
// every Koushin installation. It lives in key_release.go, which is NOT in the
// public repository (it's gitignored) and is compiled only into release builds
// (go build -tags release). Development builds use key_dev.go, which has no
// key, so statistics are switched off there instead of using an insecure key.
//
// !! NEVER CHANGE THE PRODUCTION KEY CASUALLY !!
// Every statistics file ever written is encrypted with it. A different key
// makes all existing history unreadable. To change it you must:
//   1. keep the old key and register it under its old ID in legacyKeys below,
//   2. give the new key the next ID (productionKeyID + 1),
//   3. ship a release that reads old files with the old key and re-writes them.
// Keep a secure backup of the key outside the repository.
// ---------------------------------------------------------------------------

// productionKeyID identifies the key in every file header. Bump it only as
// part of a key migration (see above).
const productionKeyID byte = 1

// legacyKeys holds retired keys (ID -> hex) so old files stay readable after
// a key migration. Empty: no key has ever been retired.
var legacyKeys = map[byte]string{}

// ProductionCodec returns the codec for this build's statistics key, or
// ErrNoKey if this build has none (development builds).
func ProductionCodec() (*Codec, error) {
	key, err := parseKeyHex(productionKeyHex)
	if err != nil {
		return nil, err
	}
	c, err := NewCodec(productionKeyID, key)
	if err != nil {
		return nil, err
	}
	for id, h := range legacyKeys {
		k, err := parseKeyHex(h)
		if err != nil {
			return nil, fmt.Errorf("stats: legacy key %d: %w", id, err)
		}
		a, err := newAEAD(k)
		if err != nil {
			return nil, err
		}
		c.old[id] = a
	}
	return c, nil
}

// parseKeyHex validates a 64-character hex key.
func parseKeyHex(s string) ([32]byte, error) {
	var key [32]byte
	s = strings.TrimSpace(s)
	if s == "" || strings.Contains(strings.ToUpper(s), "PASTE") {
		return key, ErrNoKey
	}
	if len(s) != 64 {
		return key, fmt.Errorf("stats: key must be 64 hex characters, got %d", len(s))
	}
	b, err := hex.DecodeString(s)
	if err != nil {
		return key, fmt.Errorf("stats: key is not valid hex: %w", err)
	}
	copy(key[:], b)
	if weakKey(key) {
		return [32]byte{}, fmt.Errorf("stats: key is not random (repeated bytes); generate a real key")
	}
	return key, nil
}

// weakKey rejects obviously non-random keys (all one byte value, or a short
// repeating pattern) so a placeholder can never be shipped by mistake.
func weakKey(k [32]byte) bool {
	distinct := map[byte]bool{}
	for _, b := range k {
		distinct[b] = true
	}
	return len(distinct) < 8
}
