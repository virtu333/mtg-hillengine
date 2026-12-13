package main

// Bake-off coverage check for gorge. Copy into gorge's cmd/forgec/ and run:
//   NAMES=/path/standard.txt go test ./cmd/forgec -run TestBakeoffCoverage -v
// NAMES is one card name per line (Scryfall names; a "A // B" name is looked
// up by its front face). Uses the same predicate as `make report`.

import (
	"bufio"
	"os"
	"strings"
	"testing"

	"github.com/adams-shaun/gorge/engine/effects"
	"github.com/adams-shaun/gorge/testkit/testutil"
)

func TestBakeoffCoverage(t *testing.T) {
	path := os.Getenv("NAMES")
	if path == "" {
		t.Skip("NAMES not set")
	}
	f, err := os.Open(path)
	if err != nil {
		t.Fatal(err)
	}
	defer f.Close()
	r := testutil.CorpusRegistry(t)
	sup := effects.Supported()
	r.ShapeGate = etbCopyShapeGate
	defer func() { r.ShapeGate = nil }()
	total, notFound, unsupported := 0, 0, 0
	sc := bufio.NewScanner(f)
	for sc.Scan() {
		name := strings.TrimSpace(sc.Text())
		if name == "" || strings.HasPrefix(name, "#") {
			continue
		}
		total++
		card, ok := r.Lookup(name)
		if !ok {
			card, ok = r.Lookup(strings.Split(name, " // ")[0])
		}
		if !ok {
			notFound++
			t.Logf("NOTFOUND\t%s", name)
			continue
		}
		if m := r.Unsupported(card, sup); len(m) != 0 {
			unsupported++
			t.Logf("UNSUPPORTED\t%s\t%v", name, m)
		}
	}
	t.Logf("SUMMARY total=%d playable=%d notfound=%d unsupported=%d", total, total-notFound-unsupported, notFound, unsupported)
}
