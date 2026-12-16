// Command gen writes constants.go from erk.h:
//
//	go run ./internal/constgen/gen <erk.h> <constants.go>
package main

import (
	"fmt"
	"os"

	"github.com/eywatronics/erk-engine/bindings/go/internal/constgen"
)

func main() {
	if len(os.Args) != 3 {
		fmt.Fprintln(os.Stderr, "usage: gen <erk.h> <constants.go>")
		os.Exit(2)
	}
	header, err := os.ReadFile(os.Args[1])
	if err == nil {
		var out []byte
		if out, err = constgen.Generate(header); err == nil {
			err = os.WriteFile(os.Args[2], out, 0o644)
		}
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
