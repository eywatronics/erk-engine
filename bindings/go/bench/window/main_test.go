package main

import (
	"os"
	"strings"
	"testing"
)

// The page measured is the README example's: a page that drifted would
// measure something else under the example's name.
func TestThePageIsTheExamples(t *testing.T) {
	source, err := os.ReadFile("../../examples/hello/main.go")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(source), "const page = `"+page+"`") {
		t.Fatal("bench/window's page is not examples/hello's")
	}
}
