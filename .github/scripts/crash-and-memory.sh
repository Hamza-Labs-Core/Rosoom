#!/usr/bin/env bash
# Start the real app in every way it is used, and measure it. The arguments go
# to cargo: --release, or nothing for a debug build. The table goes to the
# summary of the run, also when a gate fails.
set -uo pipefail
display=()
if [ "$RUNNER_OS" = Linux ]; then
  display=(xvfb-run -a -s "-screen 0 1600x1000x24")
fi
out="$RUNNER_TEMP/memory.txt"
${display[@]+"${display[@]}"} cargo test "$@" --locked -j 4 -p rosoom-slint --test crash_and_memory -- \
  --ignored --nocapture --test-threads=1 2>&1 | tee "$out"
status=$?
{
  echo "### Peak memory on $RUNNER_OS"
  echo
  sed -n 's/^memory //p' "$out"
} >> "$GITHUB_STEP_SUMMARY"
exit $status
