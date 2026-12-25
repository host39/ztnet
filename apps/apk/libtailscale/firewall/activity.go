// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package firewall

import (
	"encoding/json"
	"net/netip"
	"os"
	"path/filepath"
	"slices"
	"sync"
	"time"
)

const (
	// MaxEntries caps the Activity list.
	MaxEntries = 1000
	// MaxAge is how long an entry stays after its last attempt.
	MaxAge = 7 * 24 * time.Hour
)

// Entry is one Activity entry: repeats of the same app, destination and
// reason fold into it. Times are Unix seconds. The format is the Linux
// helper's.
type Entry struct {
	App         string     `json:"app"`
	Destination netip.Addr `json:"destination"`
	Domain      string     `json:"domain,omitempty"`
	Reason      Reason     `json:"reason"`
	Count       uint64     `json:"count"`
	First       int64      `json:"first"`
	Last        int64      `json:"last"`
}

// Activity holds blocked attempts, on the device only.
type Activity struct {
	mu      sync.Mutex
	path    string
	entries []Entry
	changed bool
}

// loadActivity reads saved entries; a missing or unreadable file starts an
// empty list.
func loadActivity(path string, now time.Time) *Activity {
	a := &Activity{path: path}
	if data, err := os.ReadFile(path); err == nil {
		_ = json.Unmarshal(data, &a.entries)
	}
	a.trimLocked(now)
	return a
}

func (a *Activity) record(app string, dst netip.Addr, domain string, reason Reason, now time.Time) {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.changed = true
	unix := now.Unix()
	for i := range a.entries {
		e := &a.entries[i]
		if e.App == app && e.Destination == dst && e.Reason == reason {
			e.Count++
			e.Last = unix
			if domain != "" {
				e.Domain = domain
			}
			a.trimLocked(now)
			return
		}
	}
	a.entries = append(a.entries, Entry{App: app, Destination: dst, Domain: domain, Reason: reason, Count: 1, First: unix, Last: unix})
	a.trimLocked(now)
}

// trimLocked drops entries older than seven days, then the least recent ones
// beyond the cap.
func (a *Activity) trimLocked(now time.Time) {
	oldest := now.Add(-MaxAge).Unix()
	a.entries = slices.DeleteFunc(a.entries, func(e Entry) bool { return e.Last < oldest })
	if len(a.entries) > MaxEntries {
		slices.SortStableFunc(a.entries, func(x, y Entry) int { return int(y.Last - x.Last) })
		a.entries = a.entries[:MaxEntries]
	}
}

// List returns the entries, most recent first, and never nil: the app reads a JSON list.
func (a *Activity) List(now time.Time) []Entry {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.trimLocked(now)
	out := append([]Entry{}, a.entries...)
	slices.SortStableFunc(out, func(x, y Entry) int { return int(y.Last - x.Last) })
	return out
}

// save writes the entries when they changed since the last save.
func (a *Activity) save() error {
	a.mu.Lock()
	if !a.changed || a.path == "" {
		a.mu.Unlock()
		return nil
	}
	data, err := json.Marshal(a.entries)
	a.changed = false
	a.mu.Unlock()
	if err != nil {
		return err
	}
	return writeFile(a.path, data)
}

// writeFile replaces a file atomically, and durably: without the syncs a
// power cut can leave it empty.
func writeFile(path string, data []byte) error {
	tmp, err := os.CreateTemp(filepath.Dir(path), filepath.Base(path)+".*")
	if err != nil {
		return err
	}
	defer os.Remove(tmp.Name())
	if _, err := tmp.Write(data); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Sync(); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	if err := os.Rename(tmp.Name(), path); err != nil {
		return err
	}
	dir, err := os.Open(filepath.Dir(path))
	if err != nil {
		return err
	}
	defer dir.Close()
	return dir.Sync()
}
