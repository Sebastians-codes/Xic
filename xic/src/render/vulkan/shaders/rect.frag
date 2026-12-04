#version 450
// A rectangle of one colour, or of a client's pixels. Everything leaves
// premultiplied, which is how clients send alpha.
#extension GL_EXT_nonuniform_qualifier : require

layout(set = 0, binding = 0) uniform sampler2D textures[256];

layout(location = 0) flat in vec4 paint;
layout(location = 1) flat in ivec4 from;
layout(location = 2) flat in uvec2 how;
layout(location = 0) out vec4 pixel;

const uint NONE = 0xffffffffu;
const uint OPAQUE = 0x80000000u;

void main() {
    if (how.x == NONE) {
        pixel = vec4(paint.rgb * paint.a, paint.a);
        return;
    }
    int scale = int(how.y & 0xffffu);
    ivec2 texel = from.xy + (ivec2(gl_FragCoord.xy) - from.zw) * scale;
    pixel = texelFetch(textures[nonuniformEXT(how.x)], texel, 0);
    if ((how.y & OPAQUE) != 0u) {
        pixel.a = 1.0;
    }
}
