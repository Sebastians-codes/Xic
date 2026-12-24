#!/usr/bin/env bash
# Compiles the GLSL shaders to the SPIR-V committed beside them, which the
# build only includes: run this after changing a shader. Needs glslc.
#   shaders.sh [--check]   --check fails if the committed files are stale
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../src/render/vulkan/shaders"
for source in *.vert *.frag *.comp; do
    if [[ ${1:-} == --check ]]; then
        glslc -O --target-env=vulkan1.3 "$source" -o - | cmp - "$source.spv" ||
            { echo "shaders.sh: $source.spv is stale" >&2; exit 1; }
    else
        glslc -O --target-env=vulkan1.3 "$source" -o "$source.spv"
    fi
done
