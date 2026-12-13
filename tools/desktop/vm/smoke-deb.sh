#!/bin/sh
# WeQuant's deb on a fresh Linux: installs it with apt, then checks that the app starts and opens its window.
# The CI pre-check runs it in an ubuntu:24.04 container; on a VM, run it from a desktop session.
#
#   sh smoke-deb.sh install WeQuant_X_amd64.deb   apt must pull in every library the app needs
#   sh smoke-deb.sh start WeQuant_X_amd64.deb     the app runs for 20 s and has a window (checked with xdotool when
#                                                 it is installed; otherwise look at the screen)
#
# Needs sudo, or root. Exit 1 on any failure.
set -eu

step=${1:?"install or start"}
deb=$(realpath "${2:?"the .deb file"}")
sudo=""
[ "$(id -u)" -eq 0 ] || sudo=sudo
package=$(dpkg-deb -f "$deb" Package)

case "$step" in
install)
  $sudo apt-get update -qq
  $sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y "$deb"
  app=$(dpkg -L "$package" | grep '^/usr/bin/' | head -n 1)
  missing=$(ldd "$app" | grep 'not found' || true)
  if [ -n "$missing" ]; then
    echo "FAIL: libraries missing after apt install:"
    echo "$missing"
    exit 1
  fi
  echo "OK: installed $package $(dpkg-query -W -f='${Version}' "$package") as $app; ldd finds every library"
  ;;
start)
  app=$(dpkg -L "$package" | grep '^/usr/bin/' | head -n 1)
  log=$(mktemp)
  "$app" >"$log" 2>&1 &
  pid=$!
  sleep 20
  if ! kill -0 "$pid" 2>/dev/null; then
    echo "FAIL: the app exited within 20 s. Its output:"
    cat "$log"
    exit 1
  fi
  if command -v xdotool >/dev/null 2>&1 && [ -n "${DISPLAY:-}" ]; then
    # By the app's process, not by title: without a UTF-8 locale xdotool can't read "WeQuant 微框".
    windows=$(xdotool search --onlyvisible --pid "$pid" 2>/dev/null || true)
    if [ -z "$windows" ]; then
      kill "$pid"
      echo "FAIL: the app runs but shows no window. Its output:"
      cat "$log"
      exit 1
    fi
    for w in $windows; do
      echo "window $w: $(LANG=C.UTF-8 xdotool getwindowname "$w" 2>/dev/null || echo '?')"
    done
    echo "OK: the app has been running for 20 s and its window is open"
  else
    echo "OK: the app has been running for 20 s; check on the screen that its window (WeQuant 微框) is open"
  fi
  kill "$pid"
  ;;
*)
  echo "usage: sh smoke-deb.sh install|start FILE.deb" >&2
  exit 2
  ;;
esac
