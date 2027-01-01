#!/bin/sh
# Renders the v4 pages at 2x. usage: ./render-v4.sh [page...]
here=$(cd "$(dirname "$0")" && pwd); tmp=$(mktemp -d)
for p in ${@:-map server server-light states login quick unlock}; do size=1440,900; [ $p = states ] && size=884,804
"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --headless=new --disable-gpu --hide-scrollbars --allow-file-access-from-files --force-device-scale-factor=2 --window-size=$size --virtual-time-budget=6000 --user-data-dir="$tmp" --screenshot="$here/v4-$p.png" "file://$here/src/v4-$p.html" >/dev/null 2>&1; echo "v4-$p.png"; done
