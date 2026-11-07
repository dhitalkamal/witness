#!/bin/zsh
# drives the realsites verification; outputs go to results dir
W=~/Projects/personal/witness/target/debug/witness
F=~/Projects/personal/witness/experiment/verify/realsites
R=~/Projects/personal/witness/experiment/results/verify-realsites
B=$(ls -d ~/Library/Caches/ms-playwright/chromium_headless_shell-*/chrome-headless-shell-mac-arm64/chrome-headless-shell | tail -1)
port=9420
withchrome() { # url, then command string run with $PORT
  port=$((port+1)); local url=$1; shift
  "$B" --headless=new --remote-debugging-port=$port --user-data-dir="$(mktemp -d)" "$url" >/dev/null 2>&1 &
  local pid=$!
  sleep 9
  PORT=$port eval "$@"
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
t() { local s=$(date +%s); "$@"; local rc=$?; echo "rc=$rc secs=$(( $(date +%s)-s ))"; }
run() { port=$4 # name url other portbase
  local n=$1 u=$2 o=$3
  withchrome "$u" "$W suggest --cdp http://127.0.0.1:\$PORT > $F/$n.toml 2> $R/$n.suggest.err; echo suggest rc=\$? >> $R/$n.log; ( time $W check $F/$n.toml --cdp http://127.0.0.1:\$PORT ) > $R/$n.same.out 2>&1; echo same rc=\$? >> $R/$n.log"
  withchrome "$u" "( time $W check $F/$n.toml --cdp http://127.0.0.1:\$PORT ) > $R/$n.reload.out 2>&1; echo reload rc=\$? >> $R/$n.log"
  withchrome "$o" "( time $W check $F/$n.toml --cdp http://127.0.0.1:\$PORT ) > $R/$n.other.out 2>&1; echo other rc=\$? >> $R/$n.log"
}
rm -f $R/*.log(N)
run github https://github.com/BurntSushi/ripgrep https://github.com/sharkdp/fd 9430 &
run wiki "https://en.wikipedia.org/wiki/Rust_(programming_language)" "https://en.wikipedia.org/wiki/Go_(programming_language)" 9440 &
run mdn https://developer.mozilla.org/en-US/docs/Web/HTML/Element/select https://developer.mozilla.org/en-US/docs/Web/HTML/Element/input 9450 &
run hn https://news.ycombinator.com/ https://news.ycombinator.com/newest 9460 &
run docsrs https://docs.rs/regex/latest/regex/ https://docs.rs/serde/latest/serde/ 9470 &
wait
