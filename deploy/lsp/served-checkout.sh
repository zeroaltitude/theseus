#!/usr/bin/env bash
# served-checkout.sh DIR [BRANCH]: move the checkout DIR, which a language-server service serves, to origin/BRANCH (main).
#
# Only for a checkout made for that and used for nothing else: it is detached at the branch's tip. It never forces: a
# checkout that holds an edit, or whose HEAD is a commit origin does not have, is someone's work, and is left as it is
# with an error, which the timer's log shows.
set -euo pipefail
dir=${1:?usage: served-checkout.sh DIR [BRANCH]}
branch=${2:-main}
git() { command git -C "$dir" "$@"; }

[ "$(git rev-parse --show-toplevel)" = "$(cd "$dir" && pwd -P)" ] || {
  echo "served-checkout: $dir is not the root of a checkout" >&2
  exit 2
}
if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  echo "served-checkout: $dir holds edits: it is left as it is" >&2
  exit 1
fi
# A clone that `theseus lsp setup` made has the one address it follows written in it, whatever its origin says since.
from=origin
[ -f "$dir/.git/theseus-lsp-setup" ] && from=$(cat "$dir/.git/theseus-lsp-setup")
git fetch --quiet --no-tags "$from" "+refs/heads/$branch:refs/remotes/origin/$branch"
want=$(git rev-parse "refs/remotes/origin/$branch")
have=$(git rev-parse HEAD)
[ "$have" != "$want" ] || exit 0
if ! git merge-base --is-ancestor "$have" "$want"; then
  echo "served-checkout: $dir is at $have, which origin/$branch does not hold: it is left as it is" >&2
  exit 1
fi
git -c advice.detachedHead=false checkout --quiet --no-overwrite-ignore --detach "$want"
echo "served-checkout: $dir moved from ${have:0:9} to ${want:0:9}"
