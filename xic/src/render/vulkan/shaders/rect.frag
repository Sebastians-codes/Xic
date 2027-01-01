#version 450
// A rectangle of one colour, or of a client's pixels. Everything leaves
// premultiplied, which is how clients send alpha.
#extension GL_EXT_nonuniform_qualifier : require

layout(set = 0, binding = 0) uniform sampler2D textures[256];

layout(location = 0) flat in vec4 paint;
layout(location = 1) flat in ivec2 first;
layout(location = 2) flat in uvec2 how;
layout(location = 3) flat in uvec4 from;
layout(location = 4) flat in ivec4 outline;
layout(location = 5) flat in uint corners;
layout(push_constant) uniform Screen {
    vec2 size;
    vec2 origin;
} screen;

layout(location = 0) out vec4 pixel;

const uint NONE = 0xffffffffu;
const uint OPAQUE = 0x80000000u;
const uint MIRROR_X = 1u;
const uint MIRROR_Y = 2u;
const uint SWAP = 4u;
const uint SHADOW = 0x40000000u;
const uint GRADIENT = 0x20000000u;
const uint SMOOTH = 0x10000000u;
// The most taps a side averaged under a pixel.
const uint TAPS = 4u;

// Where on the monitor this pixel is.
vec2 on_monitor() {
    return gl_FragCoord.xy + screen.origin;
}

// How far the middle of a pixel is outside a rectangle with corners of radius
// r: as render/round.rs has it.
float outside(vec2 at, vec4 box, float r) {
    vec2 half_size = box.zw * 0.5;
    vec2 q = abs(at - (box.xy + half_size)) - (half_size - r);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

// How much of this pixel a rectangle with corners of radius r covers, by the
// distance of its middle from the rounded edge: as render/round.rs has it.
float covered(vec4 box, float r) {
    return clamp(0.5 - outside(on_monitor(), box, r), 0.0, 1.0);
}

// The soft shadow of the shape, its edge spread `blur` to either side and
// hanging `offset` lower, with nothing where the shape itself covers.
float shade() {
    float r = float(corners & 0xffffu);
    float blur = max(float(from.z), 0.5);
    float offset = float(int(from.w));
    vec4 box = vec4(outline);
    float below = outside(on_monitor() - vec2(0.0, offset), box, r);
    float spread = 1.0 - smoothstep(-blur, blur, below);
    return spread * (1.0 - covered(box, r));
}

// The colour of a gradient here: from the paint's to its second one, over the
// one in the middle if it has that.
vec3 gradient() {
    vec2 along = unpackSnorm2x16(from.y);
    vec4 box = vec4(outline);
    float reach = max(dot(abs(along), box.zw), 1.0);
    float t = dot(along, on_monitor() - (box.xy + box.zw * 0.5)) / reach;
    t = clamp(t + 0.5, 0.0, 1.0);
    vec3 end = unpackUnorm4x8(from.x).rgb;
    vec4 middle = unpackUnorm4x8(from.z);
    if (middle.a == 0.0) {
        return mix(paint.rgb, end, t);
    }
    return t < 0.5 ? mix(paint.rgb, middle.rgb, 2.0 * t) : mix(middle.rgb, end, 2.0 * t - 1.0);
}

// What of this pixel the shape covers, less what the one inside a border does.
float coverage() {
    float r = float(corners & 0xffffu);
    float width = float(corners >> 16);
    vec4 box = vec4(outline);
    float whole = covered(box, r);
    if (width > 0.0) {
        vec4 inner = vec4(box.xy + width, max(box.zw - 2.0 * width, 0.0));
        vec2 at = on_monitor() - inner.xy;
        if (all(greaterThan(at, vec2(0.0))) && all(lessThan(at, inner.zw))) {
            whole = max(whole - covered(inner, max(r - width, 0.0)), 0.0);
        }
    }
    return whole;
}

// The texel at a 16.16 position of the buffer's upright picture: the
// client's transform says where the buffer holds it.
vec4 fetch(uvec2 at) {
    ivec2 texel = ivec2(at >> 16);
    ivec2 size = textureSize(textures[nonuniformEXT(how.x)], 0);
    ivec2 upright = (how.y & SWAP) != 0u ? size.yx : size;
    texel = min(texel, upright - 1);
    if ((how.y & MIRROR_X) != 0u) {
        texel.x = upright.x - 1 - texel.x;
    }
    if ((how.y & MIRROR_Y) != 0u) {
        texel.y = upright.y - 1 - texel.y;
    }
    if ((how.y & SWAP) != 0u) {
        texel = texel.yx;
    }
    return texelFetch(textures[nonuniformEXT(how.x)], texel, 0);
}

void main() {
    if (how.x == NONE && (how.y & SHADOW) != 0u) {
        float dark = paint.a * shade();
        pixel = vec4(paint.rgb * dark, dark);
        return;
    }
    // The element's opacity, and what its corners leave of this pixel.
    float seen = corners == 0u ? paint.a : paint.a * coverage();
    if (how.x == NONE) {
        vec3 rgb = (how.y & GRADIENT) != 0u ? gradient() : paint.rgb;
        pixel = vec4(rgb * seen, seen);
        return;
    }
    uvec2 at = from.xy + uvec2(ivec2(on_monitor()) - first) * from.zw;
    if ((how.y & SMOOTH) == 0u) {
        pixel = fetch(at);
    } else {
        // Drawn small: the average of what lies under this pixel.
        uvec2 taps = clamp((from.zw + 0xffffu) >> 16, uvec2(1u), uvec2(TAPS));
        vec4 sum = vec4(0.0);
        for (uint y = 0u; y < taps.y; y++) {
            for (uint x = 0u; x < taps.x; x++) {
                sum += fetch(at + from.zw * (2u * uvec2(x, y) + 1u) / (2u * taps));
            }
        }
        pixel = sum / float(taps.x * taps.y);
    }
    if ((how.y & OPAQUE) != 0u) {
        pixel.a = 1.0;
    }
    pixel *= seen;
}
