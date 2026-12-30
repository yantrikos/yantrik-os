# The updater's download (`fetch_whole`) and the harness setup's (`fetch` in common.sh) against a server on
# loopback that crawls, breaks off, refuses or cannot go on in the middle (#2161). Sourced by `yantrik-update
# selftest`; not shipped.
# shellcheck shell=bash

# The server: 3 MB of known bytes under the name of what it does. It counts requests in <dir>/<name>.count and
# notes where each began. `crawl` sends 1 MB, then 1000 bytes every 100 ms, on the first two connections;
# `breaks` hangs up after 1 MB each time; `slow` is always 40 KB/s, over 200 KB; `norange` crawls once and
# answers a range with 416; `changes` crawls once and is another file after that; `ends` sends all of it and then
# promises one byte more; `gone` is 404.
selftest_fetch_server() { # <dir>
  cat > "$1/server.py" <<'PY'
import http.server, os, sys, time
d = sys.argv[1]
whole = bytes(i * 7 % 251 for i in range(3_000_000))
open(d + "/whole", "wb").write(whole)
open(d + "/little", "wb").write(whole[:200_000])
open(d + "/changed", "wb").write(whole[::-1])


class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        name = self.path.strip("/")
        body = whole[:200_000] if name == "slow" else whole
        rng = self.headers.get("Range", "")
        more = 1 if name == "ends" else 0
        at = int(rng[6:].split("-")[0]) if rng.startswith("bytes=") else 0
        with open(f"{d}/{name}.count", "a") as f:
            f.write(f"{at}\n")
        nth = len(open(f"{d}/{name}.count").readlines())
        if name == "changes" and nth > 1:
            body = whole[::-1]
        if ((name == "lost" and at and not os.path.exists(d + "/online"))
                or (name == "ignores" and os.path.exists(d + "/offline"))):
            self.send_error(503)
            return
        if name == "gone" or (name == "norange" and at) or at >= len(body):
            self.send_response(404 if name == "gone" else 416)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        if name == "ignores":
            at = 0  # HTTP 200 with the whole body despite Range gives curl 33
        self.send_response(206 if at else 200)
        if at:
            self.send_header("Content-Range", f"bytes {at}-{len(body) - 1}/{len(body)}")
        self.send_header("Content-Length", str(len(body) - at + more))
        self.end_headers()
        rest = body[at:]
        try:
            if name == "slow":
                while rest:
                    self.wfile.write(rest[:4000]); rest = rest[4000:]; time.sleep(0.1)
            elif name in ("breaks", "lost") and len(rest) > 1_000_000:
                self.wfile.write(rest[:1_000_000]); self.wfile.flush(); self.connection.close()
            elif (name == "crawl" and nth <= 2) or (name in ("norange", "changes") and nth == 1):
                self.wfile.write(rest[:1_000_000]); rest = rest[1_000_000:]
                while rest:
                    self.wfile.write(rest[:1000]); rest = rest[1000:]; time.sleep(0.1)
            else:
                self.wfile.write(rest)
        except OSError:
            pass


s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
open(d + "/port.new", "w").write(str(s.server_port)); os.rename(d + "/port.new", d + "/port")
s.serve_forever()
PY
}

selftest_fetch() {
  local d srv port n common
  d="$(mktemp -d)" || return 1
  selftest_fetch_server "$d"
  python3 "$d/server.py" "$d" & srv=$!
  for n in $(seq 1 100); do [ -s "$d/port" ] && break; sleep 0.1; done
  port="$(cat "$d/port" 2>/dev/null)"
  # get <name> <patience>: the status, and whether the file is the whole one
  get() {
    ( info() { :; }; FETCH_PATIENCE="$2" fetch_whole "http://127.0.0.1:$port/$1" "$d/$1.out" "$(sha256sum < "${3:-$d/whole}" | cut -c1-64)" "${4:-}" >/dev/null 2>&1; echo "$?" ) | tr '\n' ' '
    cmp -s "$d/$1.out" "${3:-$d/whole}" && echo whole || echo not
  }
  echo old > "$d/crawl.out"
  is "a download that crawls twice: given up twice, and whole" "0 whole" "$(get crawl 1)"
  is "... on the third connection" "3" "$(wc -l < "$d/crawl.count" | tr -d ' ')"
  is "... which went on where it stopped, and the first began at zero" "yes" \
    "$(awk 'NR==1 && $1==0 {a=1} NR==2 && $1>=1000000 {b=1} NR==3 && $1>=2000000 {c=1} END {print (a&&b&&c)?"yes":"no"}' "$d/crawl.count")"
  is "a download that breaks off each time goes on" "0 whole" "$(get breaks 20)"
  is "a line that is slow for everything still brings it" "0 whole" "$(get slow 1 "$d/little")"
  is "a server that cannot go on in the middle: from zero" "0 whole" "$(get norange 1)"
  is "a file that changes on the server in between: from zero, not half of each" "0 whole" "$(get changes 1 "$d/changed")"
  is "all of it came and the connection ended badly: it is not fetched again" "0 whole" "$(get ends 20)"
  is "... the second connection asked only for what comes after it" "0 3000000" "$(tr '\n' ' ' < "$d/ends.count" | sed 's/ $//')"
  is "a file that is not there: refused as before (22)" "22 not" "$(get gone 20)"
  is "... asked twice, not five times" "2" "$(wc -l < "$d/gone.count" | tr -d ' ')"
  rm -f "$d"/*.count
  is "voice loses the network" "22 not" "$(get lost 1 "$d/whole" 3000000)"
  is "... and keeps the first MB" "1000000" "$(stat -c %s "$d/lost.out")"
  touch "$d/online"
  is "voice resumes through another disconnect" "0 whole" "$(get lost 1 "$d/whole" 3000000)"
  is "... only started at zero once" "1" "$(grep -cx 0 "$d/lost.count")"
  head -c 1000 "$d/whole" > "$d/crawl.out"
  is "a resumed file survives two crawling connections" "0 whole" "$(get crawl 1 "$d/whole" 3000000)"
  is "... began at its saved offset" "1000" "$(head -1 "$d/crawl.count")"
  head -c 1000 "$d/little" > "$d/slow.out"
  is "voice resumes even on a slow line" "0 whole" "$(get slow 1 "$d/little" 200000)"
  head -c 2000 "$d/whole" > "$d/norange.out"
  get norange 1 "$d/whole" 3000000 >/dev/null
  is "refused range preserves saved bytes" "2000" "$(stat -c %s "$d/norange.out")"
  cp "$d/changed" "$d/bad.out"
  is "only a complete bad file starts over" "0 whole" "$(get bad 1 "$d/whole" 3000000)"
  is "a completed file needs no network" "0 whole" "$(get bad 1 "$d/whole" 3000000)"
  is "... downloaded just once" "1" "$(wc -l < "$d/bad.count")"
  head -c 2000 "$d/whole" > "$d/ignores.out"
  is "first ignored Range preserves a partial" "33 not" "$(get ignores 1 "$d/whole" 3000000)"
  is "... still has the same bytes" "2000" "$(stat -c %s "$d/ignores.out")"
  is "second ignored Range starts from zero" "0 whole" "$(get ignores 1 "$d/whole" 3000000)"
  is "... once per Resume before the fresh request" "2000 2000 0" "$(paste -sd ' ' "$d/ignores.count")"
  is "... clears the refusal" "gone" "$([ -e "$d/ignores.out.refused" ] || echo gone)"
  head -c 2000 "$d/whole" > "$d/ignores.out"
  get ignores 1 "$d/whole" 3000000 >/dev/null
  touch "$d/offline"
  is "network failure between refusals" "22 not" "$(get ignores 1 "$d/whole" 3000000)"
  rm "$d/offline"
  is "... resets the count" "33 not" "$(get ignores 1 "$d/whole" 3000000)"
  # The harness setup's own.
  common="$(dirname "$SELF_PATH")/../../harnesses/lib/install/common.sh"
  if [ -f "$common" ]; then
    rm -f "$d"/*.count
    mkdir -p "$d/home"
    # setup <name> [<the whole one>]: the same answer as `get`, from the setup's own fetch.
    setup() {
      HOME="$d/home" YANTRIK_FETCH_PATIENCE=1 sh -c '. "$1"; fetch "$2" "$3" "$4"' "$common" "$common" "http://127.0.0.1:$port/$1" \
        "$d/setup.out" "$(sha256sum < "${2:-$d/whole}" | cut -c1-64)" >/dev/null 2>&1
      printf '%s ' "$?"; cmp -s "$d/setup.out" "${2:-$d/whole}" && echo whole || echo not
    }
    is "the setup's fetch leaves a crawl too" "0 whole" "$(setup crawl)"
    is "... and brings a file over a slow line" "0 whole" "$(setup slow "$d/little")"
    is "... and one that its server cannot go on with" "0 whole" "$(setup norange)"
    is "... and one that changes in between" "0 whole" "$(setup changes "$d/changed")"
    is "... and says when it is not there" "22 not" "$(setup gone)"
    unset -f setup
  fi
  kill "$srv" 2>/dev/null; wait "$srv" 2>/dev/null
  rm -rf "$d"
  unset -f get
}
