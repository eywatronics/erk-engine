package erk

import "fmt"

// The conveniences above the low level (M6 plan, decision 10): by
// selector, and the input a test or a headless host sends most.

// Find is the first element of the document matching selector; an error
// matching ErrNotFound if none does.
func (a *App) Find(selector string) (NodeID, error) {
	node, err := a.Query(NodeNone, selector)
	if err != nil {
		return NodeNone, err
	}
	if node == NodeNone {
		return NodeNone, fmt.Errorf("erk: no element matches %q: %w", selector, ErrNotFound)
	}
	return node, nil
}

// OnSelector calls fn when an event of kind reaches the first element
// matching selector.
func (a *App) OnSelector(selector string, kind uint32, fn func(Event)) (Subscription, error) {
	node, err := a.Find(selector)
	if err != nil {
		return 0, err
	}
	return a.On(node, kind, fn)
}

// OnClick calls fn when the first element matching selector is clicked:
//
//	app.OnClick("#send", func(erk.Event) { ... })
func (a *App) OnClick(selector string, fn func(Event)) (Subscription, error) {
	return a.OnSelector(selector, EventClick, fn)
}

// Transaction runs fn between TransactionBegin and TransactionCommit; the
// commit comes even when fn fails or panics.
func (a *App) Transaction(fn func() error) (err error) {
	if err := a.TransactionBegin(); err != nil {
		return err
	}
	defer func() {
		if commit := a.TransactionCommit(); err == nil {
			err = commit
		}
	}()
	return fn()
}

// Click is a primary button's press and release at (x, y), in CSS pixels.
func (a *App) Click(x, y float32) error {
	for _, kind := range []uint32{InputPointerDown, InputPointerUp} {
		if err := a.Input(Input{Kind: kind, X: x, Y: y, Button: ButtonPrimary}); err != nil {
			return err
		}
	}
	return nil
}

// Press is a key's press and release (KeyXxx); text for KeyCharacter.
func (a *App) Press(key uint32, text string, modifiers uint32) error {
	for _, kind := range []uint32{InputKeyDown, InputKeyUp} {
		if err := a.Input(Input{Kind: kind, Key: key, Text: text, Modifiers: modifiers}); err != nil {
			return err
		}
	}
	return nil
}

// Type types text a key at a time, as Press sends them: a space as the
// Space key, as a keyboard sends it.
func (a *App) Type(text string) error {
	for _, character := range text {
		key := uint32(KeyCharacter)
		if character == ' ' {
			key = KeySpace
		}
		if err := a.Press(key, string(character), 0); err != nil {
			return err
		}
	}
	return nil
}

// EnableDevTools binds Erk's DevTools to F12, as in Chrome: the key opens
// and closes it in a window of its own, and the page never gets it.
func (a *App) EnableDevTools() error {
	return a.DevToolsEnable(KeyF12)
}
