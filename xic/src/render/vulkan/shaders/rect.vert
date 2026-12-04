#version 450
// One rectangle per instance, six vertices each, in screen pixels.

layout(location = 0) in ivec4 rect;
layout(location = 1) in vec4 colour;

layout(push_constant) uniform Screen {
    vec2 size;
} screen;

layout(location = 0) flat out vec4 paint;

const vec2 CORNERS[6] = vec2[](
    vec2(0, 0), vec2(1, 0), vec2(0, 1),
    vec2(0, 1), vec2(1, 0), vec2(1, 1));

void main() {
    vec2 at = vec2(rect.xy) + CORNERS[gl_VertexIndex] * vec2(rect.zw);
    gl_Position = vec4(at / screen.size * 2.0 - 1.0, 0.0, 1.0);
    paint = colour;
}
