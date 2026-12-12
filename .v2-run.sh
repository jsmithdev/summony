#!/bin/sh
# Run probe v2 in layer and plain mode; timestamped screenshots every ~150ms.
cd /home/jamie/repo/summony || exit 1
for mode in layer plain; do
  rm -f /tmp/v2-$mode-dump.txt /tmp/v2-$mode-shots.txt /tmp/v2-$mode-*.png
  if [ "$mode" = layer ]; then
    ( PROBE_LAYER=1 timeout 12 ./target/debug/examples/view-min-probe > /tmp/v2-layer-dump.txt 2>&1 & echo $! > /tmp/v2-layer-pid )
  else
    ( timeout 12 ./target/debug/examples/view-min-probe > /tmp/v2-plain-dump.txt 2>&1 & echo $! > /tmp/v2-plain-pid )
  fi
  sleep 3.5
  i=0
  while [ $i -lt 30 ]; do
    T=$(date +%s.%N)
    grim /tmp/v2-$mode-$i.png
    echo "$i $T" >> /tmp/v2-$mode-shots.txt
    if [ $i -eq 7 ]; then hyprctl -j layers > /tmp/v2-$mode-layers-a.txt 2>&1; fi
    if [ $i -eq 8 ]; then hyprctl -j layers > /tmp/v2-$mode-layers-b.txt 2>&1; fi
    i=$((i+1))
    sleep 0.15
  done
  sleep 4
  if kill -0 $(cat /tmp/v2-$mode-pid) 2>/dev/null; then
    echo "$mode: probe STILL ALIVE (should have self-exited at 10s)"
  else
    echo "$mode: probe exited"
  fi
done
echo all-done
