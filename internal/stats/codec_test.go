package stats

import (
	"bytes"
	"crypto/rand"
	"errors"
	"testing"
)

func testKey(t testing.TB, seed byte) [32]byte {
	t.Helper()
	var k [32]byte
	if seed == 0 {
		_, _ = rand.Read(k[:])
		return k
	}
	for i := range k {
		k[i] = seed*31 + byte(i)*7
	}
	return k
}

func testCodec(t testing.TB) *Codec {
	t.Helper()
	c, err := NewCodec(1, testKey(t, 3))
	if err != nil {
		t.Fatal(err)
	}
	return c
}

func TestCodecRoundTripAndTamper(t *testing.T) {
	c := testCodec(t)
	msg := []byte(`{"total_anime_watched":50}`)
	sealed, err := c.Seal(kindSnapshot, msg)
	if err != nil {
		t.Fatal(err)
	}
	if bytes.Contains(sealed, []byte("total_anime")) {
		t.Fatal("plaintext visible in sealed data")
	}
	got, err := c.Open(kindSnapshot, sealed)
	if err != nil || !bytes.Equal(got, msg) {
		t.Fatalf("round trip: %v %q", err, got)
	}
	if err := c.Validate(kindSnapshot, sealed); err != nil {
		t.Fatal(err)
	}

	for i := headerSize; i < len(sealed); i++ { // flip every byte after the header
		bad := append([]byte(nil), sealed...)
		bad[i] ^= 0x01
		if _, err := c.Open(kindSnapshot, bad); err == nil {
			t.Fatalf("tampered byte %d accepted", i)
		}
	}
	if _, err := c.Open(kindJournal, sealed); !errors.Is(err, ErrFormat) {
		t.Fatalf("wrong kind: %v", err)
	}
	if _, err := c.Open(kindSnapshot, sealed[:len(sealed)-1]); err == nil {
		t.Fatal("truncated accepted")
	}
	if _, err := c.Open(kindSnapshot, append(sealed, 0)); err == nil {
		t.Fatal("trailing data accepted")
	}
	other, _ := NewCodec(1, testKey(t, 9))
	if _, err := other.Open(kindSnapshot, sealed); !errors.Is(err, ErrAuth) {
		t.Fatalf("wrong key: %v", err)
	}
	other2, _ := NewCodec(2, testKey(t, 3))
	if _, err := other2.Open(kindSnapshot, sealed); !errors.Is(err, ErrAuth) {
		t.Fatalf("unknown key id: %v", err)
	}
	// The header is authenticated too: changing the key ID byte must fail.
	bad := append([]byte(nil), sealed...)
	bad[5] = kindJournal
	if _, err := c.Open(kindJournal, bad); !errors.Is(err, ErrAuth) {
		t.Fatalf("header swap: %v", err)
	}
}

func TestNoncesUnique(t *testing.T) {
	c := testCodec(t)
	seen := map[string]bool{}
	h := c.header(kindJournal)
	for i := 0; i < 20000; i++ {
		f, err := c.sealFrame(h, []byte("x"))
		if err != nil {
			t.Fatal(err)
		}
		n := string(f[4 : 4+nonceSize])
		if seen[n] {
			t.Fatal("nonce reused")
		}
		seen[n] = true
	}
}

func TestKeyValidation(t *testing.T) {
	if _, err := NewCodec(1, [32]byte{}); !errors.Is(err, ErrNoKey) {
		t.Fatalf("zero key: %v", err)
	}
	for _, s := range []string{"", "  ", "PASTE-YOUR-64-HEX-CHARACTER-KEY-HERE"} {
		if _, err := parseKeyHex(s); !errors.Is(err, ErrNoKey) {
			t.Fatalf("%q: %v", s, err)
		}
	}
	if _, err := parseKeyHex("abcd"); err == nil {
		t.Fatal("short key accepted")
	}
	if _, err := parseKeyHex(string(bytes.Repeat([]byte("zz"), 32))); err == nil {
		t.Fatal("non-hex accepted")
	}
	if _, err := parseKeyHex(string(bytes.Repeat([]byte("ab"), 32))); err == nil {
		t.Fatal("repeated-byte key accepted")
	}
	k, err := parseKeyHex("3f1c9a7be2d4056a8c1e9f3b7d2a6c4e0b8f5d1a3c7e9b2d4f6a8c0e2b4d6f81")
	if err != nil || k == ([32]byte{}) {
		t.Fatalf("valid key rejected: %v", err)
	}
	// Development builds (no -tags release) must not have a key.
	if productionKeyHex == "" {
		if _, err := ProductionCodec(); !errors.Is(err, ErrNoKey) {
			t.Fatalf("dev build has a production key? %v", err)
		}
	} else if _, err := ProductionCodec(); err != nil {
		t.Fatalf("release key rejected: %v", err)
	}
}
