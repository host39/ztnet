// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package trusted

import (
	"testing"
	"time"
)

// silentRouter answers no router check until it is released.
type silentRouter struct{ asked, release chan struct{} }

func (silentRouter) Network() string { return "local" }
func (silentRouter) SSID() string    { return "" }
func (r silentRouter) Pin(string) string {
	r.asked <- struct{}{}
	<-r.release
	return pinA
}

func TestSilentRouterBlocksNeitherStatusNorOff(t *testing.T) {
	store := Store{Dir: t.TempDir()}
	list := Config{Enabled: true, Networks: []Network{{Name: "Home", Check: "192.168.1.1:443", Pin: pinA}}}
	if err := store.SetConfig(list); err != nil {
		t.Fatal(err)
	}
	var guard Guard
	router := silentRouter{make(chan struct{}), make(chan struct{})}
	checked := make(chan string)
	go func() {
		action, err := guard.Evaluate(store, router, KindNetwork, true, false)
		if err != nil {
			t.Error(err)
		}
		checked <- action
	}()
	<-router.asked

	off := make(chan struct{})
	go func() {
		guard.Lock() // as the status does
		guard.Unlock()
		guard.Evaluate(store, router, KindOff, false, false)
		close(off)
	}()
	select {
	case <-off:
	case <-time.After(time.Second):
		t.Fatal("off waited for the router check")
	}
	close(router.release)
	if action := <-checked; action != None || store.State() != (State{}) {
		t.Errorf("the check paused what was turned off: %q %+v", action, store.State())
	}
}
