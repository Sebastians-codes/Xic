#version 450
// One pass of a dual-Kawase blur: down to a picture half as large, back up,
// and at the last step up with the colours deepened, a little grain, and held
// no brighter than a ceiling.

layout(set = 0, binding = 0) uniform sampler2D source;

layout(push_constant) uniform Pass {
    // Where in the source the target's pixel (x, y) lies: shift + xy * scale.
    vec2 scale;
    vec2 shift;
    // How far apart the samples are, and the part of the source that counts.
    vec2 apart;
    vec2 low;
    vec2 high;
    uint kind;
    float saturation;
    float noise;
    float ceiling;
} pass;

layout(location = 0) out vec4 pixel;

const uint DOWN = 0u;
const uint LAST = 2u;

vec3 at(vec2 uv, float x, float y) {
    vec2 to = uv + pass.apart * vec2(x, y);
    return textureLod(source, clamp(to, pass.low, pass.high), 0.0).rgb;
}

void main() {
    vec2 uv = pass.shift + gl_FragCoord.xy * pass.scale;
    vec3 sum;
    if (pass.kind == DOWN) {
        sum = at(uv, 0.0, 0.0) * 4.0 + at(uv, -1.0, -1.0) + at(uv, 1.0, 1.0)
            + at(uv, 1.0, -1.0) + at(uv, -1.0, 1.0);
        sum /= 8.0;
    } else {
        sum = at(uv, -2.0, 0.0) + at(uv, 0.0, 2.0) + at(uv, 2.0, 0.0) + at(uv, 0.0, -2.0)
            + (at(uv, -1.0, 1.0) + at(uv, 1.0, 1.0) + at(uv, 1.0, -1.0) + at(uv, -1.0, -1.0)) * 2.0;
        sum /= 12.0;
    }
    if (pass.kind == LAST) {
        float grey = dot(sum, vec3(0.2126, 0.7152, 0.0722));
        sum = mix(vec3(grey), sum, pass.saturation);
        // The same grain on the same pixel every time.
        float grain = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453);
        sum += (grain - 0.5) * pass.noise;
        // So that light text reads over any window: the brightest channel
        // never passes the ceiling. Below three quarters of it all is left,
        // above, the way to white is pressed into the rest.
        sum = clamp(sum, 0.0, 1.0);
        float top = max(sum.r, max(sum.g, sum.b));
        float knee = pass.ceiling * 0.75;
        if (top > knee) {
            sum *= (knee + (pass.ceiling - knee) * (top - knee) / (1.0 - knee)) / top;
        }
    }
    pixel = vec4(clamp(sum, 0.0, 1.0), 1.0);
}
