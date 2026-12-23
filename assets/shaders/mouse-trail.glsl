// Светящаяся лента за указателем мыши.
// iMouseTrail[i]: xy место, z когда там был указатель, w = 1, если соединена с предыдущей точкой.
const float LIFE = 0.32;     // сколько секунд живёт хвост (не больше 0.38)
const float WIDTH = 5.0;     // толщина у указателя, пикселей
const float POWER = 0.85;
const vec3 HEAD = vec3(0.55, 0.90, 1.00);
const vec3 TAIL = vec3(0.65, 0.25, 1.00);

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec4 col = texture(iChannel0, fragCoord / iResolution.xy);
    float best = 0.0;
    float young = 0.0;
    for (int i = 1; i < 32; i++) {
        vec4 a = iMouseTrail[i - 1];
        vec4 b = iMouseTrail[i];
        if (b.w < 0.5 || iTime - b.z > LIFE) continue;
        vec2 d = b.xy - a.xy;
        float k = clamp(dot(fragCoord - a.xy, d) / max(dot(d, d), 0.001), 0.0, 1.0);
        float dist = distance(fragCoord, a.xy + d * k);
        float f = clamp(1.0 - (iTime - mix(a.z, b.z, k)) / LIFE, 0.0, 1.0);
        float w = WIDTH * f + 0.3;
        float g = (exp(-dist * dist / (w * w * 0.4)) + 0.3 * exp(-dist / (w * 2.0))) * f;
        if (g > best) { best = g; young = f; }
    }
    float glow = best * POWER;
    col.rgb += mix(TAIL, HEAD, young) * glow;
    col.a = max(col.a, min(glow, 1.0));
    fragColor = col;
}
