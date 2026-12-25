// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package firewall

import (
	"context"
	"errors"
	"io"
	"net"
	"net/netip"
	"sync"
	"syscall"
	"time"

	"gvisor.dev/gvisor/pkg/buffer"
	"gvisor.dev/gvisor/pkg/tcpip"
	"gvisor.dev/gvisor/pkg/tcpip/adapters/gonet"
	"gvisor.dev/gvisor/pkg/tcpip/header"
	"gvisor.dev/gvisor/pkg/tcpip/link/channel"
	"gvisor.dev/gvisor/pkg/tcpip/network/ipv4"
	"gvisor.dev/gvisor/pkg/tcpip/network/ipv6"
	"gvisor.dev/gvisor/pkg/tcpip/stack"
	"gvisor.dev/gvisor/pkg/tcpip/transport/tcp"
	"gvisor.dev/gvisor/pkg/tcpip/transport/udp"
	"gvisor.dev/gvisor/pkg/waiter"
)

const (
	forwarderNIC = 1
	forwarderMTU = 1280
	dialTimeout  = 10 * time.Second
	udpIdle      = 2 * time.Minute
	dnsIdle      = 20 * time.Second
)

// forwarder ends the flows the firewall lets through to the underlying
// network in a user space network stack and opens each again from a socket
// that bypasses the VPN. It carries internet traffic in firewall-only mode,
// for Skip Exit Node, and to the LAN.
type forwarder struct {
	stack   *stack.Stack
	link    *channel.Endpoint
	dialer  net.Dialer
	logf    func(string, ...any)
	ctx     context.Context
	cancel  context.CancelFunc
	outMu   sync.Mutex
	out     *device
	waitOut chan struct{}
	// redirect, when set by a test, changes where a flow is opened.
	redirect func(netip.AddrPort) netip.AddrPort
}

func newForwarder(protect func(fd int) bool, logf func(string, ...any)) (*forwarder, error) {
	s := stack.New(stack.Options{
		NetworkProtocols:   []stack.NetworkProtocolFactory{ipv4.NewProtocol, ipv6.NewProtocol},
		TransportProtocols: []stack.TransportProtocolFactory{tcp.NewProtocol, udp.NewProtocol},
	})
	sack := tcpip.TCPSACKEnabled(true)
	s.SetTransportProtocolOption(tcp.ProtocolNumber, &sack)
	link := channel.New(512, forwarderMTU, "")
	if err := s.CreateNIC(forwarderNIC, link); err != nil {
		return nil, errors.New(err.String())
	}
	// Accept packets for any address: the stack stands in for every server
	// the apps reach.
	s.SetPromiscuousMode(forwarderNIC, true)
	s.SetSpoofing(forwarderNIC, true)
	any4, _ := tcpip.NewSubnet(tcpip.AddrFrom4([4]byte{}), tcpip.MaskFromBytes(make([]byte, 4)))
	any6, _ := tcpip.NewSubnet(tcpip.AddrFrom16([16]byte{}), tcpip.MaskFromBytes(make([]byte, 16)))
	s.SetRouteTable([]tcpip.Route{{Destination: any4, NIC: forwarderNIC}, {Destination: any6, NIC: forwarderNIC}})

	ctx, cancel := context.WithCancel(context.Background())
	f := &forwarder{
		stack:   s,
		link:    link,
		logf:    logf,
		ctx:     ctx,
		cancel:  cancel,
		waitOut: make(chan struct{}),
	}
	f.dialer = net.Dialer{
		Timeout: dialTimeout,
		Control: func(network, address string, c syscall.RawConn) error {
			var ok bool
			if err := c.Control(func(fd uintptr) { ok = protect(int(fd)) }); err != nil {
				return err
			}
			if !ok {
				return errors.New("VpnService.protect failed")
			}
			return nil
		},
	}
	tcpForwarder := tcp.NewForwarder(s, 0, 1024, f.acceptTCP)
	s.SetTransportProtocolHandler(tcp.ProtocolNumber, tcpForwarder.HandlePacket)
	udpForwarder := udp.NewForwarder(s, f.acceptUDP)
	s.SetTransportProtocolHandler(udp.ProtocolNumber, udpForwarder.HandlePacket)
	go f.outLoop()
	return f, nil
}

func (f *forwarder) attach(d *device) {
	f.outMu.Lock()
	defer f.outMu.Unlock()
	f.out = d
}

func (f *forwarder) detach(d *device) {
	f.outMu.Lock()
	defer f.outMu.Unlock()
	if f.out == d {
		f.out = nil
	}
}

func (f *forwarder) close() {
	f.cancel()
	f.stack.Close()
	f.link.Close()
}

// inject hands a packet an app sent to the stack.
func (f *forwarder) inject(b []byte) {
	var proto tcpip.NetworkProtocolNumber
	switch b[0] >> 4 {
	case 4:
		proto = header.IPv4ProtocolNumber
	case 6:
		proto = header.IPv6ProtocolNumber
	default:
		return
	}
	pkt := stack.NewPacketBuffer(stack.PacketBufferOptions{Payload: buffer.MakeWithData(append([]byte(nil), b...))})
	f.link.InjectInbound(proto, pkt)
	pkt.DecRef()
}

// outLoop writes what the stack sends back to the apps.
func (f *forwarder) outLoop() {
	for {
		pkt := f.link.ReadContext(f.ctx)
		if pkt == nil {
			return
		}
		view := pkt.ToView()
		b := append([]byte(nil), view.AsSlice()...)
		view.Release()
		pkt.DecRef()
		f.outMu.Lock()
		out := f.out
		f.outMu.Unlock()
		if out != nil {
			out.writeOne(b)
		}
	}
}

func (f *forwarder) target(dst netip.AddrPort) string {
	if f.redirect != nil {
		dst = f.redirect(dst)
	}
	return dst.String()
}

func addrPort(addr tcpip.Address, port uint16) netip.AddrPort {
	ip, _ := netip.AddrFromSlice(addr.AsSlice())
	return netip.AddrPortFrom(ip.Unmap(), port)
}

func (f *forwarder) acceptTCP(r *tcp.ForwarderRequest) {
	id := r.ID()
	dst := addrPort(id.LocalAddress, id.LocalPort)
	ctx, cancel := context.WithTimeout(f.ctx, dialTimeout)
	defer cancel()
	server, err := f.dialer.DialContext(ctx, "tcp", f.target(dst))
	if err != nil {
		r.Complete(true)
		return
	}
	var wq waiter.Queue
	ep, tcpErr := r.CreateEndpoint(&wq)
	if tcpErr != nil {
		r.Complete(true)
		server.Close()
		return
	}
	r.Complete(false)
	ep.SocketOptions().SetKeepAlive(true)
	client := gonet.NewTCPConn(&wq, ep)
	go relayTCP(client, server.(*net.TCPConn))
}

func relayTCP(client *gonet.TCPConn, server *net.TCPConn) {
	done := make(chan struct{}, 2)
	go func() {
		io.Copy(server, client)
		server.CloseWrite()
		done <- struct{}{}
	}()
	go func() {
		io.Copy(client, server)
		client.CloseWrite()
		done <- struct{}{}
	}()
	<-done
	<-done
	client.Close()
	server.Close()
}

func (f *forwarder) acceptUDP(r *udp.ForwarderRequest) bool {
	id := r.ID()
	dst := addrPort(id.LocalAddress, id.LocalPort)
	// Connecting a UDP socket sends nothing and returns at once. Where the
	// network cannot reach the destination, as with IPv6 on one that has none,
	// the stack answers the app with "port unreachable", so it tries another
	// address without waiting.
	ctx, cancel := context.WithTimeout(f.ctx, dialTimeout)
	defer cancel()
	server, err := f.dialer.DialContext(ctx, "udp", f.target(dst))
	if err != nil {
		return false
	}
	var wq waiter.Queue
	ep, tcpErr := r.CreateEndpoint(&wq)
	if tcpErr != nil {
		server.Close()
		return false
	}
	client := gonet.NewUDPConn(&wq, ep)
	go func() {
		idle := udpIdle
		if dst.Port() == 53 {
			idle = dnsIdle
		}
		relayUDP(client, server, idle)
	}()
	return true
}

// relayUDP copies datagrams both ways until neither side sent one for idle.
func relayUDP(client *gonet.UDPConn, server net.Conn, idle time.Duration) {
	defer client.Close()
	defer server.Close()
	done := make(chan struct{}, 2)
	copyDatagrams := func(dst, src net.Conn) {
		buf := make([]byte, 65535)
		for {
			src.SetReadDeadline(time.Now().Add(idle))
			n, err := src.Read(buf)
			if err != nil {
				done <- struct{}{}
				return
			}
			dst.SetWriteDeadline(time.Now().Add(idle))
			if _, err := dst.Write(buf[:n]); err != nil {
				done <- struct{}{}
				return
			}
		}
	}
	go copyDatagrams(server, client)
	go copyDatagrams(client, server)
	<-done
}
