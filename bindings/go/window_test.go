package erk

// The window's cases, each in a process of its own: winit allows one event
// loop in a process, and wants it on the main thread. TestWindow runs this
// test binary again with ERK_GO_WINDOW_CASE set, and TestMain, on the main
// goroutine the package's init locked to the main thread, runs that case
// and exits.
//
// They need a display: CI runs them under Xvfb on Linux and on the
// runner's desktop on Windows, with ERK_WINDOW_TESTS=1. Without it they
// are skipped, except on CI on those systems, where they fail.

import (
	"errors"
	"fmt"
	"os"
	"os/exec"
	"runtime"
	"testing"
	"time"
)

const windowCase = "ERK_GO_WINDOW_CASE"

// stillRunning is how long a case runs before it writes where every
// goroutine is and exits: before TestWindow's 120 s, which kill the case
// and keep only what it wrote. A case that hung then says where.
const stillRunning = 90 * time.Second

func TestMain(m *testing.M) {
	if name := os.Getenv(windowCase); name != "" {
		run, ok := windowCases[name]
		if name == "turn_census" {
			run, ok = turnCensus, true
		}
		if !ok {
			fmt.Fprintln(os.Stderr, "no window case", name)
			os.Exit(2)
		}
		time.AfterFunc(stillRunning, func() {
			stacks := make([]byte, 1<<20)
			stacks = stacks[:runtime.Stack(stacks, true)]
			fmt.Fprintf(os.Stderr, "%s still running after %v:\n%s", name, stillRunning, stacks)
			os.Exit(3)
		})
		if err := run(); err != nil {
			fmt.Fprintln(os.Stderr, name+":", err)
			os.Exit(1)
		}
		fmt.Println(name, "ok")
		os.Exit(0)
	}
	os.Exit(m.Run())
}

func window() (*App, error) {
	// Erk's messages go to stderr: what a case wrote is all TestWindow
	// shows of it.
	app, err := NewApp(Config{
		Width: 240, Height: 120, Title: "erk go test",
		Log: func(level uint32, message string) {
			fmt.Fprintf(os.Stderr, "erk %d: %s\n", level, message)
		},
		LogLevel: LogInfo,
	})
	if err != nil {
		return nil, err
	}
	if err := app.LoadHTML(`<body style="margin: 0"><p>pencere</p></body>`); err != nil {
		app.Destroy()
		return nil, err
	}
	return app, nil
}

// settle opens the window and lets the events of its opening pass: until
// three turns in a row wait out their 50 ms.
func settle(app *App) error {
	deadline := time.Now().Add(15 * time.Second)
	for quiet := 0; quiet < 3; {
		if time.Now().After(deadline) {
			return errors.New("the window never went idle")
		}
		start := time.Now()
		if open, err := app.Pump(50 * time.Millisecond); err != nil || !open {
			return fmt.Errorf("closed while settling: %v", err)
		}
		if time.Since(start) >= 40*time.Millisecond {
			quiet++
		} else {
			quiet = 0
		}
	}
	return nil
}

func closeAndDrain(app *App) error {
	if err := app.Close(); err != nil {
		return err
	}
	for {
		open, err := app.Pump(50 * time.Millisecond)
		if err != nil || !open {
			return err
		}
	}
}

var windowCases = map[string]func() error{
	// Erk's own loop runs until the window closes, here from another
	// goroutine's posted work.
	"run_returns_when_closed": func() error {
		app, err := window()
		if err != nil {
			return err
		}
		defer app.Destroy()
		time.AfterFunc(500*time.Millisecond, func() { app.Post(func() { app.Close() }) })
		start := time.Now()
		if err := app.Run(); err != nil {
			return err
		}
		if waited := time.Since(start); waited > 30*time.Second {
			return fmt.Errorf("ran %v", waited)
		}
		return nil
	},
	// The timeout crosses as nanoseconds: turns of 200 ms for 1.5 s are a
	// handful, and turns without a limit are few while waiting for posted
	// work. Counted, not timed one by one: under Xvfb a settled window
	// still gets bursts of events. A turn that did not wait would spin
	// tens of thousands of times.
	"a_turn_waits_as_long_as_it_is_told": func() error {
		app, err := window()
		if err != nil {
			return err
		}
		defer app.Destroy()
		if err := settle(app); err != nil {
			return err
		}
		turns := 0
		for start := time.Now(); time.Since(start) < 1500*time.Millisecond; turns++ {
			if _, err := app.Pump(200 * time.Millisecond); err != nil {
				return err
			}
		}
		if turns >= 300 {
			return fmt.Errorf("%d turns of 200 ms in 1.5 s", turns)
		}
		woken := make(chan struct{})
		time.AfterFunc(300*time.Millisecond, func() { app.Post(func() { close(woken) }) })
		start := time.Now()
		turns = 0
		for waiting := true; waiting; turns++ {
			if _, err := app.Pump(NoLimit); err != nil {
				return err
			}
			select {
			case <-woken:
				waiting = false
			default:
			}
		}
		if waited := time.Since(start); turns >= 300 || waited < 250*time.Millisecond || waited > 30*time.Second {
			return fmt.Errorf("%d turns without a limit in %v", turns, waited)
		}
		return closeAndDrain(app)
	},
	// A callback's panic closes the window and comes out of Run. The
	// process's one event loop was Run's: nothing pumps after it.
	"a_panic_comes_out_of_run": func() (err error) {
		app, err := window()
		if err != nil {
			return err
		}
		defer app.Destroy()
		time.AfterFunc(500*time.Millisecond, func() { app.Post(func() { panic("pencereden") }) })
		defer func() {
			if raised := recover(); raised != "pencereden" {
				err = fmt.Errorf("raised %v", raised)
			}
		}()
		app.Run()
		return errors.New("Run returned")
	},
}

// TEMPORARY: how turns of 200 ms and turns of 0 ms are spread under CI.
func turnCensus() error {
	born := time.Now()
	app, err := window()
	if err != nil {
		return err
	}
	defer app.Destroy()
	if err := settle(app); err != nil {
		return err
	}
	settled := time.Now()
	out := fmt.Sprintf("settled at %d ms", settled.Sub(born).Milliseconds())
	for round := 0; round < 3; round++ {
		start := time.Now()
		var short []time.Duration
		buckets := [5]int{}
		turns := 0
		for time.Since(start) < 1500*time.Millisecond {
			s := time.Now()
			if _, err := app.Pump(200 * time.Millisecond); err != nil {
				return err
			}
			d := time.Since(s)
			turns++
			switch {
			case d < time.Millisecond:
				buckets[0]++
			case d < 10*time.Millisecond:
				buckets[1]++
			case d < 100*time.Millisecond:
				buckets[2]++
			case d < 190*time.Millisecond:
				buckets[3]++
			default:
				buckets[4]++
			}
			if d < 10*time.Millisecond {
				short = append(short, s.Sub(start))
			}
		}
		zero := time.Now()
		spins := 0
		for time.Since(zero) < 1500*time.Millisecond {
			if _, err := app.Pump(0); err != nil {
				return err
			}
			spins++
		}
		span := "-"
		if len(short) > 0 {
			span = fmt.Sprintf("%d..%d ms", short[0].Milliseconds(), short[len(short)-1].Milliseconds())
		}
		out += fmt.Sprintf("; round %d: %d turns [<1 <10 <100 <190 >=190 ms] = %v, short turns at %s; pump(0) %d turns", round, turns, buckets, span, spins)
	}
	fmt.Printf("CENSUS %s go: %s (raster message: see erk 3 lines, settled at +%d ms)\n", runtime.GOOS, out, settled.Sub(born).Milliseconds())
	return closeAndDrain(app)
}

// TEMPORARY: the turn census, five processes, its numbers in the failure.
func TestTurnCensus(t *testing.T) {
	if os.Getenv("ERK_WINDOW_TESTS") != "1" {
		t.Skip("needs a display")
	}
	var lines string
	for i := 0; i < 5; i++ {
		command := exec.Command(os.Args[0], "-test.run=^$")
		command.Env = append(os.Environ(), windowCase+"=turn_census")
		output, err := command.CombinedOutput()
		lines += fmt.Sprintf("%v\n%s\n", err, output)
	}
	folder := os.Getenv("RUNNER_TEMP")
	if folder == "" {
		folder = os.TempDir()
	}
	file, err := os.OpenFile(folder+"/erk-census.txt", os.O_APPEND|os.O_CREATE|os.O_WRONLY, 0o644)
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	file.WriteString(lines)
}

func TestWindow(t *testing.T) {
	if os.Getenv("ERK_WINDOW_TESTS") != "1" {
		if os.Getenv("CI") != "" && (runtime.GOOS == "linux" || runtime.GOOS == "windows") {
			t.Fatal("CI runs the window cases on Linux and Windows: set ERK_WINDOW_TESTS=1")
		}
		t.Skip("needs a display: ERK_WINDOW_TESTS=1")
	}
	for name := range windowCases {
		t.Run(name, func(t *testing.T) {
			command := exec.Command(os.Args[0], "-test.run=^$")
			command.Env = append(os.Environ(), windowCase+"="+name)
			done := make(chan struct{})
			var output []byte
			var err error
			go func() {
				output, err = command.CombinedOutput()
				close(done)
			}()
			select {
			case <-done:
			case <-time.After(120 * time.Second):
				command.Process.Kill()
				<-done
				t.Fatalf("hung:\n%s", output)
			}
			if err != nil {
				t.Fatalf("%v:\n%s", err, output)
			}
		})
	}
}
