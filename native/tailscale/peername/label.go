// Package peername turns a peer's self-reported hostname into a display label.
// Any device of the same Tailscale user chooses its own Hostinfo hostname, so
// one odd name must never break a peer list or disguise an approval prompt.
package peername

import (
	"strings"
	"unicode"
	"unicode/utf8"
)

// MaxRunes keeps labels at DNS-label length; 63 runes also fit the 253-byte
// limit that the Rust host and the mobile app check.
const MaxRunes = 63

const idPrefix = "device-"

// Label returns a non-empty, single-line label without bidi or zero-width
// characters. An unusable hostname falls back to the first label of the
// control-assigned DNS name, then to one derived from the stable node ID.
func Label(hostname, dnsName, id string) string {
	if label := clean(hostname); label != "" {
		return label
	}
	first, _, _ := strings.Cut(dnsName, ".")
	if label := clean(first); label != "" {
		return label
	}
	var b strings.Builder
	b.WriteString(idPrefix)
	for _, r := range id {
		if b.Len() == MaxRunes {
			break
		}
		if r < utf8.RuneSelf && (r == '-' || r == '_' || r == '.' || r == ':' || unicode.IsLetter(r) || unicode.IsDigit(r)) {
			b.WriteRune(r)
		}
	}
	return b.String()
}

// clean drops control, format (bidi overrides, zero-width) and invalid
// characters, folds whitespace runs to one space, trims and truncates.
func clean(value string) string {
	var b strings.Builder
	count, gap := 0, false
	for _, r := range value {
		switch {
		case unicode.IsSpace(r):
			gap = count > 0
		case r == utf8.RuneError || unicode.IsControl(r) || unicode.Is(unicode.Cf, r):
		default:
			need := 1
			if gap {
				need = 2
			}
			if count+need > MaxRunes {
				return b.String()
			}
			if gap {
				b.WriteByte(' ')
			}
			b.WriteRune(r)
			count += need
			gap = false
		}
	}
	return b.String()
}
