#version 450
// A game's picture as far as a GPU is concerned: per pixel some sums and some
// reads all over a texture of the picture's size.
layout(set = 0, binding = 0) uniform sampler2D from;
layout(push_constant) uniform Push { uint rounds; uint frame; } push;
layout(location = 0) out vec4 colour;
void main() {
    ivec2 size = textureSize(from, 0);
    ivec2 at = ivec2(gl_FragCoord.xy);
    vec4 sum = texelFetch(from, at, 0);
    uint seed = uint(at.x) * 1973u + uint(at.y) * 9277u + push.frame * 26699u;
    for (uint i = 0u; i < push.rounds; i++) {
        seed = seed * 1664525u + 1013904223u;
        ivec2 near = at + ivec2(int(seed >> 24) - 128, int((seed >> 16) & 255u) - 128);
        vec4 read = texelFetch(from, clamp(near, ivec2(0), size - 1), 0);
        for (int j = 0; j < 6; j++) read = sin(read * 1.7 + sum.yzwx);
        sum = mix(sum, read, 0.3);
    }
    colour = sum;
}
