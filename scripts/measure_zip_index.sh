#!/usr/bin/env bash
# Run only the bounded ZIP indexing scenarios from the core measurement suite.
set -euo pipefail

output=${1:?usage: measure_zip_index.sh OUTPUT_DIRECTORY}
export LC_ALL=C ARCFORGE_MEASURE_SCALE=1
source_status=$(git status --porcelain)
mkdir -- "$output"
scratch=$(mktemp -d)
worker=
cleanup() {
    if [[ -n $worker ]]; then
        kill -TERM "$worker" 2>/dev/null || true
        wait "$worker" || true
    fi
    rm -rf -- "$scratch"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

{
    git rev-parse HEAD
    if [[ -n $source_status ]]; then
        printf 'Source dirty: yes\n'
    else
        printf 'Source dirty: no\n'
    fi
    rustc --version --verbose
    uname -smr
    lscpu | awk -F: '$1 == "Architecture" || $1 == "CPU(s)" || $1 == "Model name"'
    awk '/^MemTotal:/ {print}' /proc/meminfo
    printf 'Runner image: %s %s\n' "${ImageOS:-local}" "${ImageVersion:-unknown}"
    printf 'Fixture scale: %s\nTest threads: 1\nScenario budget: 300 seconds\n' "$ARCFORGE_MEASURE_SCALE"
} > "$output/environment.txt"

# Keep compilation out of the elapsed time, memory, and scratch samples.
cargo test --locked --release -p arcforge-core --lib --no-run

measure() {
    local case_name=$1 test_name=$2 first_name=$3 first_count=$4 second_name=${5:-} second_count=${6:-}
    local case_scratch="$scratch/$case_name"
    local log="$output/$case_name.log"
    local samples="$output/$case_name.scratch.tsv"
    local sample bytes status=0
    mkdir "$case_scratch"
    printf 'unix_nanoseconds\tallocated_bytes\n' > "$samples"

    TMPDIR="$case_scratch" timeout --kill-after=10s 5m \
        /usr/bin/time -v -o "$output/$case_name.resources.txt" cargo test --locked --release -p arcforge-core --lib \
        "archive::open_progress_measure::$test_name" -- --exact --ignored --nocapture --test-threads=1 \
        > "$log" 2>&1 &
    worker=$!
    while kill -0 "$worker" 2>/dev/null; do
        # The test deletes scratch files on exit. Ignore sweeps interrupted by removal.
        if sample=$(du -s --block-size=1 -- "$case_scratch" 2>/dev/null); then
            read -r bytes _ <<< "$sample"
            printf '%s\t%s\n' "$(date +%s%N)" "$bytes" >> "$samples"
        fi
        sleep 0.25
    done
    wait "$worker" || status=$?
    worker=
    cat "$log"
    if ((status != 0)); then
        return "$status"
    fi

    # An ignored test can exit successfully after only printing an archive error.
    # Require the expected number of completed opens and corresponding cancel attempts.
    awk -F ' [|] ?' -v first_name="$first_name" -v first_count="$first_count" \
        -v second_name="$second_name" -v second_count="$second_count" '
        /MEASURE [|]/ {
            if (cancels != opens * 2) bad = 1
            name = (++opens == 1) ? first_name : second_name
            count = (opens == 1) ? first_count : second_count
            if ($2 != name || $8 != count " entries") bad = 1
        }
        /CANCEL [|]/ {
            phase = (++cancels % 2) ? 50 : 95
            if ($2 != name || $3 !~ (" [(]" phase "% of the open[)]$") ||
                ($5 != "error: archive operation cancelled" && $5 != count " entries")) bad = 1
        }
        END {
            if (opens != (second_name == "" ? 1 : 2) || cancels != opens * 2 || bad) {
                print "Unexpected ZIP indexing or cancellation result" > "/dev/stderr"
                exit 1
            }
        }
    ' "$log"
    awk -F '\t' 'NR > 1 {if ($2 > peak) peak = $2; count++}
        END {if (!count) exit 1; printf "Largest sampled scratch allocation: %d bytes (%d samples)\n", peak, count}' \
        "$samples" | tee -a "$output/$case_name.resources.txt"
}

measure zip64 measure_zip64_with_many_entries 'ZIP64, 200000 entries, 300-byte comments' 200000
measure split-zip measure_split_zip_and_byte_split 'split ZIP, 65000 entries in 8 parts' 65000 \
    'ZIP64 of 200000 entries cut into 4 numbered pieces (78 MiB)' 200000
