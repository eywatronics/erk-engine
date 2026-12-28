#!/usr/bin/env bash
# Erk sends nothing over a network and listens on no port, DevTools
# included (M7 plan, decision 10): DevTools is drawn in a window of the
# host's process, and the one way to reach it is to sit at that window.
# Remote DevTools, if it ever comes, is a design decision of its own, not a
# socket a PR opens on the way.
#
# Two ways in, both closed here:
#  1. Erk's own code: no Rust file of the workspace's crates or of the fuzz
#     targets (src, tests, examples, build scripts: a port a test opens is
#     a port opened on a developer's machine) names a socket API, outside
#     comments. Any spelling reaches a socket through one of these names:
#     `std::net` in a path or a `use` group, the socket types themselves
#     (an alias still names the type where it is imported), the C calls
#     through libc or rustix, WinSock and named pipes through windows-sys.
#     The bindings' sources (C, Go, Python, JavaScript) are scanned for
#     their languages' socket modules too.
#  2. A dependency doing it: the lock files have no server, socket or
#     network client crate. Read from the lock files, not from `cargo
#     tree`, as check-no-js-engine.sh does: a lock file resolves every
#     feature, every target and the dev-dependencies, and a renamed
#     dependency is listed under its package's own name.
set -euo pipefail

fail=0

# grep over the files listed on stdin. xargs runs it in batches, and a
# batch without a match is an answer, not a failure: only grep's own
# errors (2) fail the run.
grep_files() { xargs -d '\n' bash -c 'grep "$@"; [ $? -le 1 ]' _ "$@"; }

# 1. Erk's own code. Code lines only: a comment may explain the rule.
dirs=(crates fuzz)
for dir in "${dirs[@]}"; do
  [ -d "$dir" ] || { echo "$dir is missing"; exit 1; }
done
rust=$(git ls-files -co --exclude-standard -- 'crates/*.rs' 'fuzz/*.rs')
[ -n "$rust" ] || { echo "found no Rust files; the listing is broken"; exit 1; }
socket_rust='(\b|::)net::|std::\{[^}]*\bnet\b|\b(TcpListener|TcpStream|UdpSocket|UnixListener|UnixStream|UnixDatagram|ToSocketAddrs)\b|\blibc::(socket|bind|listen|accept4?)\b|\brustix::net\b|WinSock|CreateNamedPipe|\bsocket2\b|\bnix::sys::socket\b'
code=$(grep_files -nHvE '^[[:space:]]*//' <<< "$rust") || { echo "grep failed"; exit 1; }
rc=0
matches=$(grep -E "$socket_rust" <<< "$code") || rc=$?
case $rc in
  0)
    echo "Erk's code must open no socket (M7 plan, decision 10):"
    sed 's/^/  /' <<< "$matches"
    fail=1
    ;;
  1) echo "no socket API in the workspace's Rust code" ;;
  *) echo "grep failed with $rc"; exit 1 ;;
esac

# The bindings: each language's own way to a socket. Files git sees,
# tracked or new and not ignored, as check-bindings-no-rust.sh lists them.
[ -d bindings ] || { echo "bindings is missing"; exit 1; }
sources=$(git ls-files -co --exclude-standard -- bindings \
  | grep -E '\.(c|h|go|py|js|mjs|cjs|ts|mts|cts)$' || true)
[ -n "$sources" ] || { echo "found no binding sources; the listing is broken"; exit 1; }
socket_bindings='<(sys/socket|netinet/in|winsock2?|ws2tcpip)\.h>|(^|[^.[:alnum:]_])(socket|bind|listen|accept)[[:space:]]*\(|"net(/[a-z]+)?"|^[[:space:]]*(import|from)[[:space:]]+(socket|socketserver|http\.server|xmlrpc\.server)\b|start_(unix_)?server|['"'"'"](node:)?(net|http|https|http2|dgram|tls)['"'"'"]|createServer|Bun\.(serve|listen|connect|udpSocket)|Deno\.(listen|connect)'
found=$(grep_files -nHE "$socket_bindings" <<< "$sources") || { echo "grep failed"; exit 1; }
rc=0
matches=$(grep . <<< "$found") || rc=$?
case $rc in
  0)
    echo "the bindings must open no socket (M7 plan, decision 10):"
    sed 's/^/  /' <<< "$matches"
    fail=1
    ;;
  1) echo "no socket API in the bindings" ;;
  *) echo "grep failed with $rc"; exit 1 ;;
esac

# 2. Dependencies. Servers, sockets, event loops built on sockets, and
# network clients on crates.io, by package name.
network='^(tokio(-[a-z0-9-]+)?|mio(-[a-z-]+)?|socket2|hyper(-[a-z-]+)?|h2|h3(-[a-z-]+)?|quinn(-[a-z-]+)?|(async-|tokio-)?tungstenite|tiny_http|tiny-http|actix(-[a-z-]+)?|axum(-[a-z-]+)?|warp|rocket(_[a-z]+)?|poem(-[a-z-]+)?|salvo(_[a-z]+)?|tide|async-net|async-std|smol|websocket|ws|zmq|nng|tonic(-[a-z-]+)?|reqwest|ureq|curl(-sys)?|isahc|surf|attohttpc|minreq|rouille|iron|gotham|libp2p(-[a-z-]+)?|tarpc|interprocess|parity-tokio-ipc|ipc-channel|ntex(-[a-z-]+)?|trillium(-[a-z-]+)?|may_minihttp|uds|mio-uds|tokio-uds)$'
# Reasoned exceptions, each checked rather than trusted:
#  - tokio with no dependency but pin-project-lite: wasm-bindgen-futures
#    (WebAssembly only) uses its sync primitives. Its sockets need its
#    `net` feature, which brings mio and socket2 as its dependencies; any
#    dependency beyond pin-project-lite fails the check.
#  - zbus and uds_windows are not listed: AccessKit's Linux adapter is a
#    D-Bus client of the session bus for AT-SPI (screen readers), and opens
#    no port. async-io, polling and calloop are event loops without a
#    socket of their own.
locks=(Cargo.lock fuzz/Cargo.lock)
for lock in "${locks[@]}"; do
  [ -f "$lock" ] || { echo "$lock is missing"; exit 1; }
  names=$(awk -F'"' '/^name = "/ { print $2 }' "$lock")
  [ -n "$names" ] || { echo "found no packages in $lock; the parse is broken"; exit 1; }
  found=$(grep -E "$network" <<< "$names" | sort -u || true)
  if grep -qx tokio <<< "$found"; then
    # tokio's dependencies, every version of it in the lock.
    deps=$(awk '
      /^\[\[package\]\]/ { in_tokio = 0; in_deps = 0 }
      /^name = "tokio"$/ { in_tokio = 1 }
      in_tokio && /^dependencies = \[/ { in_deps = 1; next }
      in_deps && /^\]/ { in_deps = 0 }
      in_deps { gsub(/[",]/, ""); sub(/^ +/, ""); print }
    ' "$lock" | cut -d' ' -f1 | sort -u)
    if [ -z "$(grep -vx 'pin-project-lite' <<< "$deps" | grep -v '^$' || true)" ]; then
      found=$(grep -vx tokio <<< "$found" || true)
    else
      echo "$lock: tokio depends on more than pin-project-lite, so its exception ends:"
      sed 's/^/  /' <<< "$deps"
    fi
  fi
  if [ -n "$found" ]; then
    echo "$lock has a server, socket or network crate (M7 plan, decision 10):"
    sed 's/^/  /' <<< "$found"
    fail=1
  fi
done
[ $fail -eq 1 ] || echo "no server, socket or network crate in the lock files"
exit $fail
