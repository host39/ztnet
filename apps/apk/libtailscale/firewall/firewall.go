// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package firewall

import (
	"encoding/json"
	"errors"
	"fmt"
	"net/netip"
	"os"
	"path/filepath"
	"sync"
	"time"

	"github.com/tailscale/wireguard-go/tun"
)

// Host is what the filter needs from Android.
type Host interface {
	// Owner returns the UID that owns a TCP or UDP connection
	// (ConnectivityManager.getConnectionOwnerUid), or -1.
	Owner(proto uint8, local, remote netip.AddrPort) int
	// Packages returns the package names of a UID.
	Packages(uid int) []string
	// Network returns the underlying network: WiFi, Mobile, or "" for any
	// other (Ethernet, none).
	Network() Medium
}

// Routes is what the filter needs to know about the VPN as it stands.
type Routes struct {
	// Connected is true while Tailscale carries the tailnet (combined mode)
	// and false in firewall-only mode.
	Connected bool
	// Tailscale holds Tailscale's routes except default routes: the tailnet
	// and the subnet routes accepted from peers.
	Tailscale []netip.Prefix
	// Exit is true while Tailscale routes the internet to an exit node.
	Exit bool
	// Bypass holds Tailscale's local routes (the LAN while an exit node
	// allows LAN access), which stay off the exit node.
	Bypass []netip.Prefix
	// LAN holds the directly connected subnets of the underlying network.
	LAN []netip.Prefix
	// DNS holds the VPN's DNS servers.
	DNS []netip.Addr
	// SplitAllow and Split are the inherited split tunnelling list: while
	// the firewall is on, the apps it keeps off the VPN skip the exit node
	// instead. With SplitAllow the list names the apps that use the VPN.
	SplitAllow bool
	Split      []string
}

// Action is what happens to a packet an app sent.
type Action uint8

const (
	Drop Action = iota
	// ToTailscale passes the packet to Tailscale's own packet path.
	ToTailscale
	// Forward hands the packet to the forwarder, which sends the flow out on
	// the underlying network.
	Forward
)

// firstAppUID is Android's Process.FIRST_APPLICATION_UID; lower app IDs are
// the system, which the rules never match.
const firstAppUID = 10000

// flowIdle is how long a flow's decision is kept without packets.
const flowIdle = 5 * time.Minute

// ownerRetry is how long a flow keeps its decision when Android did not name
// the owner. It cannot while the VPN is starting, and must be asked again
// then, or a blocked app would keep the flow.
const ownerRetry = time.Second

var (
	tailnet4 = netip.MustParsePrefix("100.64.0.0/10")
	tailnet6 = netip.MustParsePrefix("fd7a:115c:a1e0::/48")
)

// Firewall decides each flow apps send into the VPN.
type Firewall struct {
	dir     string
	host    Host
	protect func(fd int) bool
	logf    func(string, ...any)
	now     func() time.Time

	names    *names
	activity *Activity

	mu  sync.Mutex
	off bool
	// damaged is true while the saved rules could not be read.
	damaged bool
	// generation counts the changes that made the decisions stale, so that
	// one made before a change is not kept after it.
	generation uint64
	rules      Rules
	policy     *Policy
	routes     Routes
	split      map[string]bool
	flows      map[flow]decision
	frags      map[fragKey]decision
	apps       map[int]appInfo
	swept      time.Time
	fwd        *forwarder
	stopSave   chan struct{}
}

type decision struct {
	action Action
	// uid owns the flow, or is -1.
	uid  int
	last time.Time
	// expires is set when the owner was unknown.
	expires time.Time
}

type appInfo struct {
	packages []string
	at       time.Time
}

const rulesFile = "firewall.json"
const activityFile = "firewall-activity.json"

// Beside the rules: a copy of the last document that was saved, and what was
// found where the rules could not be read.
const (
	goodFile   = "firewall.json.good"
	brokenFile = "firewall.json.broken"
)

// offFile exists while the member keeps the firewall off.
const offFile = "firewall-off"

// New loads the rules and Activity saved in dir. protect marks a socket so
// it bypasses the VPN (VpnService.protect).
func New(dir string, host Host, protect func(fd int) bool, logf func(string, ...any)) (*Firewall, error) {
	f := &Firewall{
		dir:      dir,
		host:     host,
		protect:  protect,
		logf:     logf,
		now:      time.Now,
		flows:    make(map[flow]decision),
		frags:    make(map[fragKey]decision),
		apps:     make(map[int]appInfo),
		stopSave: make(chan struct{}),
	}
	f.names = newNames(f.listed)
	f.activity = loadActivity(filepath.Join(dir, activityFile), f.now())
	f.policy = &Policy{}
	f.load()
	if _, err := os.Stat(filepath.Join(dir, offFile)); err == nil {
		f.off = true
	} else if !errors.Is(err, os.ErrNotExist) {
		return nil, err
	}
	go f.saveLoop()
	return f, nil
}

// listed reports whether some rule lists a name.
func (f *Firewall) listed(name string) bool {
	f.mu.Lock()
	policy := f.policy
	f.mu.Unlock()
	for i := range policy.Apps {
		if policy.Apps[i].Lists(name) {
			return true
		}
	}
	return false
}

// load reads the saved rules. Where they cannot be read, the last good copy
// holds, or no rule at all, and the next document saved repairs them.
func (f *Firewall) load() {
	rules, policy, err := readRules(filepath.Join(f.dir, rulesFile))
	switch {
	case err == nil:
		f.rules, f.policy = rules, policy
		return
	case errors.Is(err, os.ErrNotExist):
		return
	}
	f.damaged = true
	f.logf("firewall: saved rules: %v", err)
	if data, err := os.ReadFile(filepath.Join(f.dir, rulesFile)); err == nil {
		if err := writeFile(filepath.Join(f.dir, brokenFile), data); err != nil {
			f.logf("firewall: keeping the damaged rules: %v", err)
		}
	}
	rules, policy, err = readRules(filepath.Join(f.dir, goodFile))
	if err != nil {
		f.logf("firewall: the copy of the rules: %v", err)
		return
	}
	f.rules, f.policy = rules, policy
}

func readRules(path string) (Rules, *Policy, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return Rules{}, nil, err
	}
	return ParseRules(data)
}

// Close saves Activity and stops the forwarder.
func (f *Firewall) Close() {
	f.mu.Lock()
	fwd := f.fwd
	f.fwd = nil
	f.mu.Unlock()
	if fwd != nil {
		fwd.close()
	}
	close(f.stopSave)
	f.activity.save()
}

func (f *Firewall) saveLoop() {
	ticker := time.NewTicker(30 * time.Second)
	defer ticker.Stop()
	for {
		select {
		case <-f.stopSave:
			return
		case <-ticker.C:
			if err := f.activity.save(); err != nil {
				f.logf("firewall: saving activity: %v", err)
			}
		}
	}
}

// Enabled reports whether the firewall has something to enforce: the member
// did not turn it off and some app has a rule.
func (f *Firewall) Enabled() bool {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.enabledLocked()
}

func (f *Firewall) enabledLocked() bool {
	return !f.off && len(f.policy.Apps) > 0
}

// SetOn saves the member's switch. Off keeps the rules and enforces none.
func (f *Firewall) SetOn(on bool) error {
	path := filepath.Join(f.dir, offFile)
	if on {
		if err := os.Remove(path); err != nil && !errors.Is(err, os.ErrNotExist) {
			return err
		}
	} else {
		if err := os.MkdirAll(f.dir, 0o700); err != nil {
			return err
		}
		if err := writeFile(path, nil); err != nil {
			return err
		}
	}
	f.mu.Lock()
	defer f.mu.Unlock()
	f.off = !on
	f.resetLocked()
	return nil
}

// Rules returns the rule document.
func (f *Firewall) Rules() []byte {
	f.mu.Lock()
	defer f.mu.Unlock()
	rules := f.rules
	if rules.Apps == nil {
		rules.Apps = []AppRule{}
	}
	data, _ := json.Marshal(rules)
	return data
}

// SetRules validates a rule document, saves it, and applies it to new and
// open flows. On an error the rules in force stay.
func (f *Firewall) SetRules(data []byte) error {
	rules, policy, err := ParseRules(data)
	if err != nil {
		return err
	}
	if rules.Apps == nil {
		rules.Apps = []AppRule{}
	}
	saved, err := json.Marshal(rules)
	if err != nil {
		return err
	}
	if err := os.MkdirAll(f.dir, 0o700); err != nil {
		return err
	}
	if err := writeFile(filepath.Join(f.dir, rulesFile), saved); err != nil {
		return err
	}
	// The rules are saved; a copy that cannot be written does not undo that.
	if err := writeFile(filepath.Join(f.dir, goodFile), saved); err != nil {
		f.logf("firewall: copying the rules: %v", err)
	}
	f.mu.Lock()
	f.damaged = false
	f.rules, f.policy = rules, policy
	f.resetLocked()
	f.mu.Unlock()
	return nil
}

// SetRoutes updates what the filter knows about the VPN.
func (f *Firewall) SetRoutes(r Routes) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.routes = r
	f.split = make(map[string]bool, len(r.Split))
	for _, p := range r.Split {
		f.split[p] = true
	}
	f.resetLocked()
}

// Reset forgets every flow decision, for example after the underlying
// network changed, so the next packet of each flow is decided again.
func (f *Firewall) Reset() {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.resetLocked()
}

func (f *Firewall) resetLocked() {
	f.generation++
	clear(f.flows)
	clear(f.frags)
	clear(f.apps)
}

// Activity returns blocked attempts, most recent first.
func (f *Firewall) Activity() []Entry {
	return f.activity.List(f.now())
}

// Wrap puts the filter in front of a TUN device. In firewall-only mode
// (connected false) nothing goes to Tailscale and the returned device needs
// no reader.
func (f *Firewall) Wrap(dev tun.Device) tun.Device {
	return newDevice(f, dev)
}

func (f *Firewall) forwarder() *forwarder {
	f.mu.Lock()
	defer f.mu.Unlock()
	if f.fwd == nil {
		fwd, err := newForwarder(f.protect, f.uidOf, f.logf)
		if err != nil {
			f.logf("firewall: forwarder: %v", err)
			return nil
		}
		f.fwd = fwd
	}
	return f.fwd
}

// decide is called for every packet an app sends into the VPN.
func (f *Firewall) decide(p packet) Action {
	now := f.now()
	f.mu.Lock()
	if now.Sub(f.swept) > time.Minute {
		f.sweepLocked(now)
	}
	if p.later {
		d, ok := f.frags[p.fragKey()]
		f.mu.Unlock()
		if ok {
			return d.action
		}
		return Drop
	}
	key := p.flow()
	if d, ok := f.flows[key]; ok && (d.expires.IsZero() || now.Before(d.expires)) {
		d.last = now
		f.flows[key] = d
		if p.fragged {
			f.frags[p.fragKey()] = d
		}
		f.mu.Unlock()
		return d.action
	}
	routes, policy, generation := f.routes, f.policy, f.generation
	f.mu.Unlock()

	action, uid, owned := f.newFlow(p, routes, policy, now)

	f.mu.Lock()
	// The rules or the VPN changed while Android was asked: the flow's next
	// packet is decided again.
	if generation != f.generation {
		f.mu.Unlock()
		return action
	}
	d := decision{action: action, uid: uid, last: now}
	if !owned {
		d.expires = now.Add(ownerRetry)
	}
	if p.proto == protoTCP || p.proto == protoUDP {
		if len(f.flows) >= maxFlows {
			dropOne(f.flows)
		}
		f.flows[key] = d
	}
	if p.fragged {
		if len(f.frags) >= maxFlows {
			dropOne(f.frags)
		}
		f.frags[p.fragKey()] = d
	}
	f.mu.Unlock()
	return action
}

// maxFlows caps the decisions kept. Dropping one only means that its flow is
// decided again.
const maxFlows = 16384

func dropOne[K comparable](m map[K]decision) {
	for k := range m {
		delete(m, k)
		return
	}
}

// uidOf names the app behind a flow the forwarder carries, or -1.
func (f *Firewall) uidOf(key flow) int {
	f.mu.Lock()
	defer f.mu.Unlock()
	if d, ok := f.flows[key]; ok {
		return d.uid
	}
	return -1
}

func (f *Firewall) sweepLocked(now time.Time) {
	f.swept = now
	for k, d := range f.flows {
		if now.Sub(d.last) > flowIdle {
			delete(f.flows, k)
		}
	}
	for k, d := range f.frags {
		if now.Sub(d.last) > time.Minute {
			delete(f.frags, k)
		}
	}
	for uid, info := range f.apps {
		if now.Sub(info.at) > flowIdle {
			delete(f.apps, uid)
		}
	}
}

// newFlow decides a flow. It also returns the UID that owns it, or -1, and
// reports whether Android named its owner.
func (f *Firewall) newFlow(p packet, routes Routes, policy *Policy, now time.Time) (Action, int, bool) {
	path := classify(p, routes)
	viaTailscale := routes.Connected && (path == Tailnet || inAny(routes.Tailscale, p.dst))
	if p.proto != protoTCP && p.proto != protoUDP {
		// Android names owners of TCP and UDP only; ICMP to the tailnet goes
		// to Tailscale, and the forwarder carries no ICMP.
		if viaTailscale {
			return ToTailscale, -1, true
		}
		return Drop, -1, true
	}
	// Private DNS in automatic mode tries DNS over TLS to the VPN's DNS
	// servers, which hides the names Only These Sites needs. Refusing it
	// makes Android fall back to plain DNS.
	if p.proto == protoTCP && p.dport == 853 && policy.NeedsDNS() && containsAddr(routes.DNS, p.dst) {
		return Drop, -1, true
	}

	app, packages, uid, owned := f.owner(p, now)
	rule := policy.findAny(packages)
	conn := Connection{App: app, Destination: p.dst, Path: path}
	if path == Internet {
		conn.Network = f.host.Network()
	}
	verdict := policy.verdictFor(rule, conn)
	if !verdict.Allow && rule != nil && rule.Mode == Limit && *verdict.Reason == ReasonSites {
		for _, name := range f.names.lookup(p.dst, now) {
			conn.Domain = name
			if v := policy.verdictFor(rule, conn); v.Allow {
				verdict = v
				break
			}
		}
	}
	if !verdict.Allow {
		f.activity.record(app, p.dst, conn.Domain, *verdict.Reason, now)
		return Drop, uid, owned
	}
	skip := verdict.Exit == ExitSkip || (rule != nil && rule.SkipExit) || f.splitSkips(routes, packages)
	switch path {
	case Tailnet:
		if routes.Connected {
			return ToTailscale, uid, owned
		}
		return Drop, uid, owned
	case LAN:
		// Whether the LAN goes through the exit node stays Tailscale's
		// Local Network Access setting (the bypass routes).
		if routes.Connected && routes.Exit && !skip && !inAny(routes.Bypass, p.dst) &&
			!p.dst.IsLinkLocalUnicast() && !p.dst.IsMulticast() {
			return ToTailscale, uid, owned
		}
		return Forward, uid, owned
	case DNS:
		if viaTailscale || (routes.Connected && routes.Exit && !inAny(routes.Bypass, p.dst)) {
			return ToTailscale, uid, owned
		}
		return Forward, uid, owned
	}
	if routes.Connected && routes.Exit && !skip {
		return ToTailscale, uid, owned
	}
	return Forward, uid, owned
}

// owner returns the app name Activity shows and the packages of the UID
// that owns the flow, both empty for the system, the UID, and whether Android
// named it.
func (f *Firewall) owner(p packet, now time.Time) (string, []string, int, bool) {
	uid := f.host.Owner(p.proto, netip.AddrPortFrom(p.src, p.sport), netip.AddrPortFrom(p.dst, p.dport))
	if uid < 0 || uid%100000 < firstAppUID {
		return "", nil, uid, uid >= 0
	}
	f.mu.Lock()
	info, ok := f.apps[uid]
	f.mu.Unlock()
	if !ok {
		info = appInfo{packages: f.host.Packages(uid), at: now}
		f.mu.Lock()
		f.apps[uid] = info
		f.mu.Unlock()
	}
	if len(info.packages) == 0 {
		return fmt.Sprintf("uid:%d", uid), nil, uid, true
	}
	// Apps that share a UID share a rule: the first package with one.
	f.mu.Lock()
	rule := f.policy.findAny(info.packages)
	f.mu.Unlock()
	if rule != nil {
		return rule.App, info.packages, uid, true
	}
	return info.packages[0], info.packages, uid, true
}

func (p *Policy) findAny(packages []string) *App {
	for _, pkg := range packages {
		if app := p.Find(pkg); app != nil {
			return app
		}
	}
	return nil
}

func (f *Firewall) splitSkips(routes Routes, packages []string) bool {
	if len(packages) == 0 || len(routes.Split) == 0 {
		return false
	}
	f.mu.Lock()
	defer f.mu.Unlock()
	listed := false
	for _, pkg := range packages {
		if f.split[pkg] {
			listed = true
		}
	}
	return listed != routes.SplitAllow
}

// classify says where a destination lies.
func classify(p packet, routes Routes) Path {
	dst := p.dst
	switch {
	case (p.proto == protoUDP || p.proto == protoTCP) && p.dport == 53:
		return DNS
	case tailnet4.Contains(dst), tailnet6.Contains(dst), inAny(routes.Tailscale, dst):
		return Tailnet
	case dst.IsLinkLocalUnicast(), dst.IsMulticast(), dst.IsLoopback(), dst == netip.AddrFrom4([4]byte{255, 255, 255, 255}),
		inAny(routes.LAN, dst), inAny(routes.Bypass, dst):
		return LAN
	}
	return Internet
}

// LocalNetwork reports whether a prefix of the underlying interface is small
// enough to be a local network. A wider mask, such as the /1 a hostile network
// hands out, is a way to the internet.
func LocalNetwork(prefix netip.Prefix) bool {
	if prefix.Addr().Is4() {
		return prefix.Bits() >= 8
	}
	return prefix.Bits() >= 48
}

func inAny(prefixes []netip.Prefix, addr netip.Addr) bool {
	for _, p := range prefixes {
		if p.Contains(addr) {
			return true
		}
	}
	return false
}

func containsAddr(addrs []netip.Addr, addr netip.Addr) bool {
	for _, a := range addrs {
		if a == addr {
			return true
		}
	}
	return false
}

// Status is what the screens and the control path show.
type Status struct {
	// On is the member's switch, Enabled whether there is something to enforce.
	On        bool `json:"on"`
	Enabled   bool `json:"enabled"`
	Apps      int  `json:"apps"`
	Flows     int  `json:"flows"`
	Connected bool `json:"connected"`
	Exit      bool `json:"exit"`
	// Damaged is true while the saved rules could not be read.
	Damaged bool `json:"damaged,omitempty"`
}

// Status returns the current state.
func (f *Firewall) Status() Status {
	f.mu.Lock()
	defer f.mu.Unlock()
	return Status{
		On:        !f.off,
		Enabled:   f.enabledLocked(),
		Apps:      len(f.policy.Apps),
		Flows:     len(f.flows),
		Connected: f.routes.Connected,
		Exit:      f.routes.Exit,
		Damaged:   f.damaged,
	}
}

// snoop records DNS answers on their way to apps. Only the answer to a flow
// from this device counts: anyone on the tailnet can send a packet from port 53.
func (f *Firewall) snoop(b []byte) {
	if len(b) < 28 {
		return
	}
	p, ok := parse(b)
	if !ok || p.sport != 53 || p.later {
		return
	}
	f.mu.Lock()
	_, asked := f.flows[p.reply()]
	f.mu.Unlock()
	if asked {
		f.names.snoop(p, f.now())
	}
}
