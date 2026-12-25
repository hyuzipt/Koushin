//go:build release

package main

import "errors"

// Release builds have no preview data.
func wrappedPreviewBundle(string) (*wrappedBundle, error) {
	return nil, errors.New("--wrapped-preview is only available in development builds")
}
