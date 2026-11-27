#!/bin/sh
# Imports the passwords saved in Zen (or Firefox, LibreWolf) into Wardlight.
#
#   scripts/import-zen.sh [export.csv]
#
# Zen encrypts its saved logins with its own key store, so this doesn't read
# Zen's files behind its back. Zen exports them for you instead:
#
#   1. In Zen, open about:logins
#   2. ⋯ menu (top right) → Export passwords… → confirm with your Mac password
#   3. Save it (the default is logins.csv in Downloads)
#
# Then this script merges the file into your vault with `wardlight import`
# (it shows what will change and asks first) and deletes the plain-text
# export afterwards. Each Zen profile has its own passwords: repeat for each
# profile you use.
set -eu

here=$(cd "$(dirname "$0")/.." && pwd)
bin=""
for b in /Applications/Wardlight.app/Contents/MacOS/wardlight "$HOME/Applications/Wardlight.app/Contents/MacOS/wardlight" \
    "$here/dist/Wardlight.app/Contents/MacOS/wardlight" "$here/target/release/wardlight"; do
    if [ -x "$b" ]; then bin="$b"; break; fi
done
if [ -z "$bin" ]; then
    echo "Wardlight isn't built or installed. Run scripts/bundle-macos.sh first." >&2
    exit 1
fi

if pgrep -x wardlight >/dev/null 2>&1; then
    echo "Quit Wardlight first (⌘Q): the app would overwrite the import when it next saves." >&2
    exit 1
fi

csv="${1:-}"
if [ -z "$csv" ]; then
    csv="$HOME/Downloads/logins.csv"
    if [ ! -f "$csv" ]; then
        cat <<EOF
Export your passwords from Zen first:

  1. In Zen, open about:logins
  2. ⋯ menu (top right) → Export passwords… → confirm with your Mac password
  3. Save it as $csv

EOF
        if [ -d /Applications/Zen.app ]; then
            open -a Zen
        fi
        printf "Waiting for %s (Ctrl+C to stop)" "$csv"
        while [ ! -f "$csv" ]; do
            sleep 2
            printf "."
        done
        echo
        sleep 1 # let Zen finish writing
    fi
fi

if [ ! -f "$csv" ]; then
    echo "No such file: $csv" >&2
    exit 1
fi

# The export holds every password in plain text: delete it after a good import.
"$bin" import "$csv" --delete-source
