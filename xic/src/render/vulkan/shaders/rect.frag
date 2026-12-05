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
const uint MIRROR_X = 1u;
const uint MIRROR_Y = 2u;
const uint SWAP = 4u;

void main() {
    if (how.x == NONE) {
        pixel = vec4(paint.rgb * paint.a, paint.a);
        return;
    }
    uvec2 within = uvec2(ivec2(gl_FragCoord.xy) - first);
    ivec2 texel = ivec2((from.xy + within * from.zw) >> 16);
    // That is a pixel of the buffer's upright picture: the client's
    // transform says where the buffer holds it.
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
    pixel = texelFetch(textures[nonuniformEXT(how.x)], texel, 0);
    if ((how.y & OPAQUE) != 0u) {
        pixel.a = 1.0;
    }
}
