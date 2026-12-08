package main

import (
	"bufio"
	"context"
	"io"
	"net"
	"strings"
	"time"
)

// Only one Koushin runs at a time. The first copy listens on instanceAddr;
// a second copy (e.g. started by clicking a koushin:// invite link) passes its
// argument to the first one and exits.
const instanceAddr = "127.0.0.1:45222"

// forwardToRunningInstance sends the command-line argument (an invite link)
// to the Koushin that is already running.
func forwardToRunningInstance(args []string) {
	if len(args) == 0 || strings.TrimSpace(args[0]) == "" {
		return
	}
	conn, err := net.DialTimeout("tcp", instanceAddr, 2*time.Second)
	if err != nil {
		return
	}
	defer conn.Close()
	_ = conn.SetWriteDeadline(time.Now().Add(2 * time.Second))
	_, _ = io.WriteString(conn, "open "+strings.TrimSpace(args[0])+"\n")
}

// serveInstanceMessages handles links forwarded by later copies of Koushin.
func serveInstanceMessages(ctx context.Context, ln net.Listener) {
	go func() {
		<-ctx.Done()
		ln.Close()
	}()
	for {
		conn, err := ln.Accept()
		if err != nil {
			return
		}
		go func(c net.Conn) {
			defer c.Close()
			_ = c.SetReadDeadline(time.Now().Add(2 * time.Second))
			line, err := bufio.NewReader(io.LimitReader(c, 1024)).ReadString('\n')
			if err != nil && line == "" {
				return
			}
			if arg, ok := strings.CutPrefix(strings.TrimSpace(line), "open "); ok {
				handleDeepLink(ctx, arg)
			}
		}(conn)
	}
}
