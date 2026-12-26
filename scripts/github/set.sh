#!/usr/bin/env bash
# The settings of this repository on GitHub that hold for everyone (issue 180), kept here so that they can be read and
# reviewed. The maintainer's to run, once, with his own `gh`:
#
#   scripts/github/set.sh OWNER/NAME show     what stands there now; changes nothing
#   scripts/github/set.sh OWNER/NAME set      sets what follows, and shows it again
#
# 1. main.json, a ruleset for main that names nobody who may pass it by: main is never deleted and never pushed over.
#    (GitHub's pages do not say outright that this holds for the repository's administrator too: look, once it is set.) Every road of today goes on: Theseus's joins and the project's builds push main forward by one signed
#    commit, a take does the same, and gh-pages and all other branches are not named by it.
# 2. Somebody's first pull request waits for a press on GitHub before its checks run. This is GitHub's default and stands
#    already; it is set again so that it is written down.
# 3. A private way to report what could hurt somebody, which CONTRIBUTING.md points to.
# 4. The label `fault`, which the issue form puts on a report.
#
# Weighed, and left out, because each would stop a road of today:
#   required signatures          GitHub looks at every commit of a push, and the commit a fix is sent as is not signed (its merge is)
#   a pull request for each push the project's own builds and joins push main forward themselves
#   required status checks       the same: main's gate runs before such a push, on the project's machines, not on GitHub
#   a linear history             a join is a merge
# "All external contributors" in place of 2 would ask for that press at each push of each stranger. The checks hold no secret
# and may write nothing, so what a second change can do there is use GitHub's time, not the project's money.
set -euo pipefail
[ $# = 2 ] && [[ $1 == */* ]] || { sed -n '2,8p' "$0" >&2; exit 2; }
repo=$1 here="$(cd "$(dirname "$0")" && pwd)"
name="$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["name"])' "$here/main.json")"
ruleset() { gh api "repos/$repo/rulesets" --jq ".[] | select(.name == \"$name\") | .id"; }

show() {
  echo "rulesets:"; gh api "repos/$repo/rulesets" --jq '.[] | "  \(.name): \(.enforcement)"'
  echo "a first pull request's checks:"; gh api "repos/$repo/actions/permissions/fork-pr-contributor-approval" --jq '"  " + .approval_policy'
  echo "private reports:"; gh api "repos/$repo/private-vulnerability-reporting" --jq '"  \(.enabled)"'
  echo "the label fault:"; if gh api "repos/$repo/labels/fault" --silent 2>/dev/null; then echo "  there"; else echo "  not there"; fi
}

case $2 in
  show) ;;
  set)
    id="$(ruleset)"
    if [ -n "$id" ]; then
      gh api -X PUT "repos/$repo/rulesets/$id" --input "$here/main.json" --silent
    else
      gh api -X POST "repos/$repo/rulesets" --input "$here/main.json" --silent
    fi
    gh api -X PUT "repos/$repo/actions/permissions/fork-pr-contributor-approval" -f approval_policy=first_time_contributors --silent
    gh api -X PUT "repos/$repo/private-vulnerability-reporting" --silent
    gh api "repos/$repo/labels/fault" --silent 2>/dev/null ||
      gh api -X POST "repos/$repo/labels" -f name=fault -f color=d73a4a -f description="Something is wrong, reported by somebody" --silent
    ;;
  *) sed -n '2,8p' "$0" >&2; exit 2 ;;
esac
show
