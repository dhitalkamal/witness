#!/bin/sh
# run every conduit route twice; usage: run-all.sh  (needs the app on 127.0.0.1:4100)
cd "$(dirname "$0")/../../.." || exit 3
W=./target/debug/witness
D=experiment/verify/conduit
R=experiment/results/verify-conduit
export CONDUIT_PW=Passw0rd-test1
S=$RANDOM
UA=ua$S
UB=ub$S
for n in 1 2; do
  case $n in 1) U=$UA;; 2) U=$UB;; esac
  /usr/bin/time -p $W run $D/signup.toml --input user=$U --input email=$U@example.com --input-env password=CONDUIT_PW --receipts $R/receipts > $R/signup-run$n.out 2>&1; echo "signup run$n exit $?"
done
# later routes log in as the first user (signed up in signup run 1)
for r in relogin create edit comment; do
  for n in 1 2; do
    /usr/bin/time -p $W run $D/$r.toml --input user=$UA --input email=$UA@example.com --input-env password=CONDUIT_PW --input "title=Witness $r $S-$n" --receipts $R/receipts > $R/$r-run$n.out 2>&1; echo "$r run$n exit $?"
  done
done
