package erk

import (
	"errors"
	"fmt"
)

// Status is a status code of erk.h other than ERK_OK. The ErrXxx
// constants are the codes, for errors.Is:
//
//	if errors.Is(err, erk.ErrStaleNode) { ... }
type Status int32

// The statuses of erk.h (M6 plan, decision 7).
const (
	// A null pointer, bad UTF-8, a value out of range.
	ErrInvalidArgument Status = errInvalidArgument
	// The node was removed, belongs to a replaced document or another app.
	ErrStaleNode Status = errStaleNode
	// Called from a thread other than the app's UI thread; nothing was done.
	ErrWrongThread Status = errWrongThread
	// The caller's buffer was too small (the binding sizes its own).
	ErrBufferTooSmall Status = errBufferTooSmall
	// No such thing: no attribute, no frame yet, no subscription.
	ErrNotFound Status = errNotFound
	// Not allowed inside a callback.
	ErrReentrant Status = errReentrant
	// The call panicked; the app is now poisoned.
	ErrPanic Status = errPanic
	// An earlier call panicked; only Destroy works.
	ErrPoisoned Status = errPoisoned
	// The platform could not make the window or run its event loop.
	ErrPlatform Status = errPlatform
)

var statusNames = map[Status]string{
	ErrInvalidArgument: "invalid argument",
	ErrStaleNode:       "stale node",
	ErrWrongThread:     "wrong thread",
	ErrBufferTooSmall:  "buffer too small",
	ErrNotFound:        "not found",
	ErrReentrant:       "reentrant",
	ErrPanic:           "panic",
	ErrPoisoned:        "poisoned",
	ErrPlatform:        "platform",
}

func (s Status) Error() string {
	if name, ok := statusNames[s]; ok {
		return "erk: " + name
	}
	return fmt.Sprintf("erk: unknown status %d", int32(s))
}

// Error is a call into Erk that failed: Function is the C function, Status
// its code. errors.Is(err, erk.ErrStaleNode) matches it by its status.
type Error struct {
	Status   Status
	Function string
	// For Apply: the position of the mutation that stopped the batch.
	FailedAt int
}

func (e *Error) Error() string {
	name, ok := statusNames[e.Status]
	if !ok {
		name = "unknown status"
	}
	return fmt.Sprintf("%s: %s (%d)", e.Function, name, int32(e.Status))
}

// Is matches a status: errors.Is(err, erk.ErrNotFound).
func (e *Error) Is(target error) bool {
	status, ok := target.(Status)
	return ok && status == e.Status
}

// ErrDestroyed is a call on an app after its Destroy.
var ErrDestroyed = errors.New("erk: the app is destroyed")

// AbiMismatchError is a library of another ABI than the binding's: no
// other call is made (M6 plan, decision 9).
type AbiMismatchError struct {
	Library, Binding uint32
}

func (e *AbiMismatchError) Error() string {
	return fmt.Sprintf("erk: the library is ABI %s, this binding ABI %s",
		version(e.Library), version(e.Binding))
}

func version(abi uint32) string {
	return fmt.Sprintf("%d.%d", abi>>16, abi&0xFFFF)
}
