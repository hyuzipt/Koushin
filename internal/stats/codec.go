package stats

import (
	"crypto/aes"
	"crypto/cipher"
	"crypto/rand"
	"encoding/binary"
	"errors"
	"fmt"
	"io"
)

// Container format, shared by every statistics file:
//
//	header (8 bytes): "KSTA" | format version | file kind | key ID | reserved
//	then one or more frames: uint32 length (little endian) | 12-byte nonce | ciphertext+GCM tag
//
// The header is used as additional authenticated data for every frame, so a
// frame can't be moved into a file of another kind or format version without
// failing authentication. Every frame has its own random nonce.

const (
	headerSize    = 8
	formatVersion = 1
	nonceSize     = 12
	maxFrameSize  = 64 << 20 // sanity limit when parsing lengths
)

var magic = [4]byte{'K', 'S', 'T', 'A'}

// File kinds.
const (
	kindJournal  byte = 1
	kindSnapshot byte = 2
	kindMarker   byte = 3
)

var (
	// ErrNoKey means this build has no statistics key (see key.go), so
	// statistics are disabled rather than written with an insecure key.
	ErrNoKey = errors.New("stats: no encryption key in this build")
	// ErrAuth means a frame failed authentication: wrong key, corruption or tampering.
	ErrAuth = errors.New("stats: data failed integrity check")
	// ErrFormat means the data isn't a statistics container this version understands.
	ErrFormat = errors.New("stats: unrecognised file format")
)

// Codec encrypts and decrypts statistics frames with AES-256-GCM.
// It is safe for concurrent use.
type Codec struct {
	keyID byte
	aead  cipher.AEAD
	// Older keys, by ID, kept only to read files written before a key
	// change (see key.go). Empty today.
	old map[byte]cipher.AEAD
}

// NewCodec builds a codec for a 32-byte key with the given key ID.
func NewCodec(keyID byte, key [32]byte) (*Codec, error) {
	if keyID == 0 {
		return nil, errors.New("stats: key ID 0 is reserved")
	}
	var zero [32]byte
	if key == zero {
		return nil, ErrNoKey
	}
	aead, err := newAEAD(key)
	if err != nil {
		return nil, err
	}
	return &Codec{keyID: keyID, aead: aead, old: map[byte]cipher.AEAD{}}, nil
}

func newAEAD(key [32]byte) (cipher.AEAD, error) {
	block, err := aes.NewCipher(key[:])
	if err != nil {
		return nil, err
	}
	return cipher.NewGCM(block)
}

// header builds the 8-byte file header for a kind of file.
func (c *Codec) header(kind byte) []byte {
	return []byte{magic[0], magic[1], magic[2], magic[3], formatVersion, kind, c.keyID, 0}
}

// parseHeader validates a file header and returns the AEAD to use for it.
func (c *Codec) parseHeader(h []byte, wantKind byte) (cipher.AEAD, error) {
	if len(h) < headerSize || h[0] != magic[0] || h[1] != magic[1] || h[2] != magic[2] || h[3] != magic[3] {
		return nil, ErrFormat
	}
	if h[4] != formatVersion {
		return nil, fmt.Errorf("%w: format version %d", ErrFormat, h[4])
	}
	if h[5] != wantKind {
		return nil, fmt.Errorf("%w: file kind %d, want %d", ErrFormat, h[5], wantKind)
	}
	if h[6] == c.keyID {
		return c.aead, nil
	}
	if a, ok := c.old[h[6]]; ok {
		return a, nil
	}
	return nil, fmt.Errorf("%w: written with unknown key ID %d", ErrAuth, h[6])
}

// sealFrame encrypts plaintext into a length-prefixed frame.
func (c *Codec) sealFrame(header, plaintext []byte) ([]byte, error) {
	out := make([]byte, 4+nonceSize, 4+nonceSize+len(plaintext)+c.aead.Overhead())
	if _, err := io.ReadFull(rand.Reader, out[4:4+nonceSize]); err != nil {
		return nil, fmt.Errorf("stats: random nonce: %w", err)
	}
	out = c.aead.Seal(out, out[4:4+nonceSize], plaintext, header)
	binary.LittleEndian.PutUint32(out[:4], uint32(len(out)-4))
	return out, nil
}

// openFrame decrypts the body of a frame (nonce + ciphertext).
func openFrame(aead cipher.AEAD, header, body []byte) ([]byte, error) {
	if len(body) < nonceSize+aead.Overhead() {
		return nil, ErrAuth
	}
	pt, err := aead.Open(nil, body[:nonceSize], body[nonceSize:], header)
	if err != nil {
		return nil, ErrAuth
	}
	return pt, nil
}

// Seal encrypts a single document (for snapshot-style files): header + one frame.
func (c *Codec) Seal(kind byte, plaintext []byte) ([]byte, error) {
	h := c.header(kind)
	f, err := c.sealFrame(h, plaintext)
	if err != nil {
		return nil, err
	}
	return append(h, f...), nil
}

// Open decrypts a single-document file written by Seal and verifies its
// integrity. Trailing data after the frame is rejected.
func (c *Codec) Open(kind byte, data []byte) ([]byte, error) {
	if len(data) < headerSize+4 {
		return nil, ErrFormat
	}
	aead, err := c.parseHeader(data[:headerSize], kind)
	if err != nil {
		return nil, err
	}
	n := int(binary.LittleEndian.Uint32(data[headerSize : headerSize+4]))
	body := data[headerSize+4:]
	if n != len(body) {
		return nil, ErrAuth
	}
	return openFrame(aead, data[:headerSize], body)
}

// Validate reports whether data is an intact single-document file of kind.
func (c *Codec) Validate(kind byte, data []byte) error {
	_, err := c.Open(kind, data)
	return err
}
