#!/usr/bin/env bash
# What is new in Smooth since docs/SMOOTH.md. Fetches and counts; merges and builds nothing.
set -euo pipefail
cd "$(dirname "$0")/.."
line() { sed -n "s/^- $1: //p" docs/SMOOTH.md; }
last=$(line "Last checked commit"); day=$(line "Last checked")
git remote get-url smooth >/dev/null 2>&1 || {
  git remote add smooth https://github.com/fursonek/smooth.git
  git remote set-url --push smooth no-push
}
git fetch --quiet --no-tags smooth main || { echo "Smooth could not be reached. Last checked $day."; exit 0; }
n=$(git rev-list --count "$last..smooth/main")
if [ "$n" = 0 ]; then echo "Nothing new in Smooth. Last checked $day."; exit 0; fi
echo "Smooth has $n new commits, the newest from $(git log -1 --format=%cs smooth/main). Last checked $day."
if [ "${1:-}" = --list ]; then git log --reverse --stat --format='%n%h %cs %s' "$last..smooth/main"; fi
