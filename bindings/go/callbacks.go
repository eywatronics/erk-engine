package erk

// The trampolines C calls, exported for erk.go's preamble. A file with
// //export may only declare in its preamble, so the C side that takes
// their addresses is in erk.go.

/*
#include <stdint.h>
#include "erk.h"
*/
import "C"

import (
	"runtime/cgo"
	"unsafe"
)

// entryOf is the entry whose handle C passed as user_data.
func entryOf(userData unsafe.Pointer) *entry {
	return cgo.Handle(uintptr(userData)).Value().(*entry)
}

// run calls a callback; its panic is kept for the call into Erk that ran
// it, which panics with it when it returns.
func (e *entry) run(fn func()) {
	defer func() {
		if r := recover(); r != nil {
			e.app.pending = append(e.app.pending, r)
			if e.app.inRun && e.app.c != nil {
				C.erk_app_close(e.app.c)
			}
		}
	}()
	fn()
}

//export erkGoEvent
func erkGoEvent(userData unsafe.Pointer, app *C.ErkApp, event *C.ErkEvent) {
	e := entryOf(userData)
	copied := Event{
		Kind:          uint32(event.kind),
		Phase:         uint32(event.phase),
		Target:        NodeID(event.target),
		CurrentTarget: NodeID(event.current_target),
		X:             float64(event.x),
		Y:             float64(event.y),
		Modifiers:     uint32(event.modifiers),
		Text:          lent(event.text),
		Key:           uint32(event.key),
		Command:       lent(event.command),
		Source:        NodeID(event.source),
	}
	e.run(func() { e.event(copied) })
}

//export erkGoPost
func erkGoPost(userData unsafe.Pointer, app *C.ErkApp) {
	e := entryOf(userData)
	e.run(e.post)
}

//export erkGoResource
func erkGoResource(userData unsafe.Pointer, app *C.ErkApp, request C.uint64_t, kind C.uint32_t, url C.ErkStr) {
	e := entryOf(userData)
	address := lent(url)
	e.run(func() { e.resource(uint64(request), uint32(kind), address) })
}

//export erkGoLog
func erkGoLog(userData unsafe.Pointer, level C.uint32_t, message C.ErkStr) {
	e := entryOf(userData)
	text := lent(message)
	e.run(func() { e.log(uint32(level), text) })
}

//export erkGoClipboardRead
func erkGoClipboardRead(userData unsafe.Pointer, text *C.ErkStr) C.ErkStatus {
	e := entryOf(userData)
	var value string
	found := false
	e.run(func() { value, found = e.read() })
	if !found {
		return errNotFound
	}
	// Erk copies it before the call that asked returns; it lives here until
	// the next read, or the destroy.
	free(e.keep)
	e.keep = str(value)
	*text = e.keep
	return statusOK
}

//export erkGoClipboardWrite
func erkGoClipboardWrite(userData unsafe.Pointer, text C.ErkStr) {
	e := entryOf(userData)
	value := lent(text)
	e.run(func() { e.write(value) })
}

//export erkGoDestroy
func erkGoDestroy(userData unsafe.Pointer) {
	h := cgo.Handle(uintptr(userData))
	free(h.Value().(*entry).keep)
	h.Delete()
	live.Add(-1)
}
