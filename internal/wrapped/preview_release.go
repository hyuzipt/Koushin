//go:build release

package wrapped

import "errors"

// Release builds have no preview data.
func wrappedPreviewBundle(string) (*wrappedBundle, error) {
	return nil, errors.New("--wrapped-preview is only available in development builds")
}
