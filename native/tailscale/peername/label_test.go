package peername

import (
	"strings"
	"testing"
	"unicode/utf8"
)

func TestLabelStripsInvisibleAndControlCharacters(t *testing.T) {
	for input, want := range map[string]string{
		"my laptop":                       "my laptop",
		"  my\t\tlaptop\n":                "my laptop",
		"evil\u202Egnp.exe":               "evilgnp.exe",
		"a\u200Bb\u200Ec\u2066d\u061Ce":   "abcde",
		"x\u2028y\u00A0z":                 "x y z",
		"bad\xffutf8\x00\x1b[31m":         "badutf8[31m",
		"\ufeffzero\u2060width\u00adsoft": "zerowidthsoft",
	} {
		if got := Label(input, "", "n1"); got != want {
			t.Errorf("Label(%q) = %q, want %q", input, got, want)
		}
	}
}

func TestLabelTruncatesWithoutTrailingSpace(t *testing.T) {
	long := Label(strings.Repeat("é", 300), "", "n1")
	if utf8.RuneCountInString(long) != MaxRunes || len(long) > 253 {
		t.Fatalf("label not bounded: %d runes, %d bytes", utf8.RuneCountInString(long), len(long))
	}
	spaced := Label(strings.Repeat("a", MaxRunes-1)+" b", "", "n1")
	if spaced != strings.Repeat("a", MaxRunes-1) {
		t.Fatalf("label = %q", spaced)
	}
}

func TestLabelFallsBackToDNSNameThenNodeID(t *testing.T) {
	if got := Label("\u200B\t", "phone.tail1234.ts.net.", "nABC"); got != "phone" {
		t.Fatalf("DNS fallback = %q", got)
	}
	if got := Label("", "", "nABC123CNTRL"); got != "device-nABC123CNTRL" {
		t.Fatalf("ID fallback = %q", got)
	}
	if got := Label("", "", strings.Repeat("n", 200)); len(got) != MaxRunes || !strings.HasPrefix(got, "device-") {
		t.Fatalf("ID fallback not bounded: %q", got)
	}
}
