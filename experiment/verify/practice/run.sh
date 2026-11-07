#!/bin/sh
# usage: run.sh route [extra args]; logs to results/verify-practice
cd ~/Projects/personal/witness
r=$1; shift; b=$(basename $r .toml); o=experiment/results/verify-practice
s=$(date +%s)
perl -e 'alarm 120; exec @ARGV' ./target/debug/witness run experiment/verify/practice/$b.toml --receipts $o/rc-$b "$@" >$o/$b.out 2>$o/$b.err
c=$?; e=$(date +%s)
echo "== $b exit=$c time=$((e-s))s"; cat $o/$b.out $o/$b.err
