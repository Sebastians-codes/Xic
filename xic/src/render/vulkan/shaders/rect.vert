#version 450
// One rectangle per instance, six vertices each, in screen pixels.

layout(location = 0) in ivec4 rect;
layout(location = 1) in vec4 colour;
layout(location = 2) in uvec2 source;
layout(location = 3) in uint textured;
layout(location = 4) in uint mode;
layout(location = 5) in uvec2 step;
layout(location = 6) in ivec4 shape;
layout(location = 7) in uint rounding;

// The size of what is drawn into, and where on the monitor it begins.
layout(push_constant) uniform Screen {
    vec2 size;
    vec2 origin;
} screen;

layout(location = 0) flat out vec4 paint;
// The first pixel; the texture position under it and from one pixel to the
// next, in 16.16.
layout(location = 1) flat out ivec2 first;
layout(location = 2) flat out uvec2 how;
layout(location = 3) flat out uvec4 from;
layout(location = 4) flat out ivec4 outline;
layout(location = 5) flat out uint corners;

const vec2 CORNERS[6] = vec2[](
    vec2(0, 0), vec2(1, 0), vec2(0, 1),
    vec2(0, 1), vec2(1, 0), vec2(1, 1));

void main() {
    vec2 at = vec2(rect.xy) + CORNERS[gl_VertexIndex] * vec2(rect.zw);
    gl_Position = vec4((at - screen.origin) / screen.size * 2.0 - 1.0, 0.0, 1.0);
    paint = colour;
    first = rect.xy;
    from = uvec4(source, step);
    how = uvec2(textured, mode);
    outline = shape;
    corners = rounding;
}
