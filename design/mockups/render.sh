#!/bin/sh
# Renders mockup HTML to PNG with headless Chrome.
# usage: ./render.sh <page.html> <out.png> [width] [height] [#light]
CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
here=$(cd "$(dirname "$0")" && pwd)
"$CHROME" --headless=new --disable-gpu --hide-scrollbars --allow-file-access-from-files \
  --force-device-scale-factor=1 --window-size="${3:-1280},${4:-800}" --virtual-time-budget=4000 \
  --screenshot="$here/$2" "file://$here/src/$1$5" >/dev/null 2>&1
echo "$2"
