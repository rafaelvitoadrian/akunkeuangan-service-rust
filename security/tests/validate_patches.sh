#!/bin/sh
# Check every patch against a disposable clone. The working tree is not changed.
set -eu
root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
base=${1:-562307e}
work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT
git clone -q --shared --no-checkout "$root" "$work/repo"
git -C "$work/repo" checkout -q --detach "$base"
status=0
for patch in "$root"/security/patches/*.patch "$root"/security/tests/*.patch; do
  if git -C "$work/repo" apply --check "$patch" 2>/dev/null; then
    git -C "$work/repo" apply "$patch"
    git -C "$work/repo" apply -R "$patch"
    if [ -z "$(git -C "$work/repo" status --porcelain)" ]; then
      echo "OK      $(basename "$patch")"; continue
    fi
    git -C "$work/repo" reset -q --hard; git -C "$work/repo" clean -qfd
  fi
  echo "FAILED  $(basename "$patch")"; status=1
done
git -C "$work/repo" apply "$root/security/patches/ALL_SECURITY_FIXES.patch"
git -C "$work/repo" apply --check "$root/security/patches/SEC-033.patch" \
  && echo "OK      SEC-033.patch on top of ALL_SECURITY_FIXES.patch" || status=1
exit $status
