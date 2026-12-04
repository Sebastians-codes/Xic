#version 450
// A rectangle of one colour, or of a client's pixels. Everything leaves
// premultiplied, which is how clients send alpha.
#extension GL_EXT_nonuniform_qualifier : require

layout(set = 0, binding = 0) uniform sampler2D textures[256];

layout(location = 0) flat in vec4 paint;
layout(location = 1) flat in ivec2 first;
layout(location = 2) flat in uvec2 how;
layout(location = 3) flat in uvec4 from;
layout(location = 0) out vec4 pixel;

const uint NONE = 0xffffffffu;
const uint OPAQUE = 0x80000000u;

void main() {
    if (how.x == NONE) {
        pixel = vec4(paint.rgb * paint.a, paint.a);
        return;
    }
    uvec2 within = uvec2(ivec2(gl_FragCoord.xy) - first);
    ivec2 texel = ivec2((from.xy + within * from.zw) >> 16);
    ivec2 last = textureSize(textures[nonuniformEXT(how.x)], 0) - 1;
    pixel = texelFetch(textures[nonuniformEXT(how.x)], min(texel, last), 0);
    if ((how.y & OPAQUE) != 0u) {
        pixel.a = 1.0;
    }
}
