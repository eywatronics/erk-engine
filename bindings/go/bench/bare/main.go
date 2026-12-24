// Go alone, for the host languages' memory measurement (M6.6,
// tests/hosts/memory.ps1): a program built with cgo, as one using Erk is,
// that never loads Erk and waits. Its memory is Go's own share.
//
//	go run ./bench/bare
package main

import "C"

import "time"

func main() {
	time.Sleep(time.Hour)
}
