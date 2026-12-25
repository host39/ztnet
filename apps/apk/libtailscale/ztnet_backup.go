// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

// ZTNET: backup and restore on the device (#52). The format and the restore
// are in package backup; this file connects them to the firewall, the
// trusted networks and the backend.

package libtailscale

import (
	"encoding/json"
	"errors"
	"time"

	"github.com/tailscale/tailscale-android/libtailscale/backup"
	"github.com/tailscale/tailscale-android/libtailscale/trusted"
	"tailscale.com/ipn"
	"tailscale.com/ipn/ipnlocal"
	"tailscale.com/ipn/ipnstate"
)

// BackupCreate returns the device's configuration as a backup file. It holds
// no keys. dir is the trusted networks' directory.
func BackupCreate(application Application, dir string) (string, error) {
	return withDevice(application, dir, func(d backup.Device) (any, error) {
		return backup.Create(d, time.Now())
	})
}

// BackupPreview checks a backup file and returns {"current","backup",
// "skipped"} without changing anything.
func BackupPreview(application Application, dir, document string) (string, error) {
	return withDevice(application, dir, func(d backup.Device) (any, error) {
		plan, _, err := backup.Plan(d, []byte(document), time.Now())
		return plan, err
	})
}

// BackupRestore replaces the device's configuration with a backup file, all
// of it or nothing, and returns the same as BackupPreview.
func BackupRestore(application Application, dir, document string) (string, error) {
	return withDevice(application, dir, func(d backup.Device) (any, error) {
		return backup.Restore(d, []byte(document), time.Now())
	})
}

func withDevice(application Application, dir string, do func(backup.Device) (any, error)) (string, error) {
	app, ok := application.(*App)
	if !ok {
		return "", errors.New("the app is not running")
	}
	app.ready.Wait()
	// Held throughout, so no pause or resume comes in between.
	trustedMu.Lock()
	defer trustedMu.Unlock()
	result, err := do(backupDevice{app.backend, trusted.Store{Dir: dir}})
	if err != nil {
		return "", err
	}
	data, err := json.Marshal(result)
	return string(data), err
}

type backupDevice struct {
	backend *ipnlocal.LocalBackend
	store   trusted.Store
}

func (d backupDevice) Rules() (string, error)         { return FirewallRules() }
func (d backupDevice) SetRules(document string) error { return FirewallSetRules(document) }

// Trusted gives what holds of a damaged list, so that a restore can replace it.
func (d backupDevice) Trusted() (trusted.Config, error) {
	c, _ := d.store.Config()
	return c, nil
}
func (d backupDevice) SetTrusted(c trusted.Config) error { return d.store.SetConfig(c) }
func (d backupDevice) Paused() bool                      { return d.store.State().Paused != "" }
func (d backupDevice) Prefs() ipn.PrefsView              { return d.backend.Prefs() }
func (d backupDevice) Status() *ipnstate.Status          { return d.backend.Status() }
func (d backupDevice) EditPrefs(mp *ipn.MaskedPrefs) error {
	_, err := d.backend.EditPrefs(mp)
	return err
}
