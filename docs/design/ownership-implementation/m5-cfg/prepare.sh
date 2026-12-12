#!/usr/bin/env bash
# Run in the repository root. Supply a new directory outside the checkout.
set -euo pipefail
out=${1:?expected a new directory for the two sets of example sources}
source_dir=$(cd "$(dirname "$0")" && pwd)
examples=crates/llvmkit-ir/examples
review=docs/design/ownership-implementation
slice=4b80a59530703c54f396465f6452d879946d24f7
mkdir "$out"
for side in base head; do
    rev=$slice
    if [[ $side == base ]]; then rev=fa413c65000d61cd7a7601dcecb448fc6a7f94d2; fi
    mkdir "$out/$side"
    git archive "$rev" docs/design/ownership-feasibility/measure.{rs,py} \
        "$examples"/checked-transforms/src/{clone_loop,debug_info,spill_invoke}.rs \
        "$examples"/lifter_session/src/main.rs | tar -xf - -C "$out/$side"
    git archive "$slice" "$review"/{measure.py,record.rs,phases.rs,warm.rs,sizes.rs} \
        | tar -xf - -C "$out/$side"
    mkdir "$out/$side/isolated"
    cp "$out/$side/$review/warm.rs" "$out/$side/isolated/"
done
patch --batch --forward --fuzz=0 -p1 -d "$out" < "$source_dir/consumers.diff"
(cd "$out" && sha256sum --quiet -c "$source_dir/inputs.sha256")
