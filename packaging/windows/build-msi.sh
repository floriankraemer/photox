#!/bin/sh
# usage: build-msi.sh <photox.exe> <semver> <out.msi>   (paths relative to the repository root: wixl rejects absolute ones)
set -eu
exe=$1 version=$2 out=$3
cd "$(dirname "$0")/../.."

# MSI versions are numeric MAJOR.MINOR.PATCH: drop any pre-release or build suffix.
numeric=${version%%[-+]*}
case $numeric in
  *.*.*) ;;
  *) echo "not a MAJOR.MINOR.PATCH version: $version" >&2; exit 1 ;;
esac

wixl -a x64 -D Version="$numeric" -D Exe="$exe" -D Icon=assets/icon.ico -o "$out" packaging/windows/photox.wxs
