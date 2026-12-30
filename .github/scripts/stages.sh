#!/usr/bin/env bash
set -euo pipefail
day=${REPORT_DATE:-$(TZ=Asia/Seoul date +%F)}
if [[ $GITHUB_EVENT_NAME == schedule ]]; then
  offset=2580
  if [[ $BRIEFING_EDITION == general ]]; then offset=-33420; fi
  day=$(date -u -d "@$(( $(date -d "$CREATED_AT" +%s) + offset ))" +%F)
fi
[[ $day =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}$ ]]
name="daily-v2-$BRIEFING_EDITION-$day"
echo "name=$name" >> "$GITHUB_OUTPUT"
if [[ $PHASE == prepare ]]; then
  [[ $day == "$(TZ=Asia/Seoul date +%F)" && $BUNDLE_KEY =~ ^[[:xdigit:]]{64}[[:space:]]*$ ]]
fi
# An API outage must not silently trigger another generation.
run=$(gh api "repos/$GITHUB_REPOSITORY/actions/artifacts?name=$name" \
  --jq '[.artifacts[] | select(.expired == false and .workflow_run.head_branch == "main")] | first | .workflow_run.id // empty')
if [[ -n $run ]]; then
  gh run download "$run" --repo "$GITHUB_REPOSITORY" --name "$name" --dir incoming
  mv incoming/ready.enc .
  node .github/scripts/bundle.mjs open "$day"
  tar -xf ready.tar
  if [[ $PHASE == prepare ]]; then
    echo 'BRIEFING_PHASE=skip' >> "$GITHUB_ENV"
  else
    echo 'BRIEFING_PHASE=resume' >> "$GITHUB_ENV"
  fi
elif [[ $PHASE == prepare ]]; then
  echo 'BRIEFING_PHASE=prepare' >> "$GITHUB_ENV"
fi
