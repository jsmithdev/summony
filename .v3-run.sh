#!/bin/sh
# Run probe v3 (layer mode only), timestamped screenshots every ~150ms.
cd /home/jamie/repo/summony || exit 1
rm -f /tmp/v3-dump.txt /tmp/v3-shots.txt /tmp/v3-*.png
( PROBE_LAYER=1 timeout 12 ./target/debug/examples/view-min-probe > /tmp/v3-dump.txt 2>&1 & echo $! > /tmp/v3-pid )
sleep 3.5
i=0
while [ $i -lt 22 ]; do
  T=$(date +%s.%N)
  grim /tmp/v3-$i.png
  echo "$i $T" >> /tmp/v3-shots.txt
  i=$((i+1))
  sleep 0.15
done
sleep 5
if kill -0 $(cat /tmp/v3-pid) 2>/dev/null; then
  echo "probe STILL ALIVE"
else
  echo "probe exited"
fi
