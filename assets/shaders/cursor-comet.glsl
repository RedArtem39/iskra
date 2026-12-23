// Комета: светящийся хвост от прошлого места курсора к новому.
const float LIFE = 0.35;     // сколько секунд живёт хвост
const float WIDTH = 0.42;    // толщина у головы, доля высоты строки
const float POWER = 0.9;

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec4 col = texture(iChannel0, fragCoord / iResolution.xy);
    float t = clamp((iTime - iTimeCursorChange) / LIFE, 0.0, 1.0);
    vec2 a = iPreviousCursor.xy + vec2(iPreviousCursor.z, -iPreviousCursor.w) * 0.5;
    vec2 b = iCurrentCursor.xy + vec2(iCurrentCursor.z, -iCurrentCursor.w) * 0.5;
    float len = distance(a, b);
    if (t < 1.0 && len > 1.0 && iPreviousCursor.w > 0.0) {
        float tail = 1.0 - pow(1.0 - t, 3.0);              // хвост догоняет голову
        vec2 s = mix(a, b, tail);
        vec2 d = b - s;
        float k = clamp(dot(fragCoord - s, d) / max(dot(d, d), 0.001), 0.0, 1.0);
        float dist = distance(fragCoord, s + d * k);
        float w = max(iCurrentCursor.w, 18.0) * WIDTH * (0.15 + 0.85 * k);
        float core = exp(-dist * dist / (w * w * 0.18));
        float halo = exp(-dist / w) * 0.35;
        float g = (core + halo) * (0.2 + 0.8 * k) * (1.0 - t) * POWER;
        vec3 tint = mix(vec3(0.45, 0.35, 1.0), iCurrentCursorColor.rgb, k);
        col.rgb += tint * g;
        col.a = max(col.a, min(g, 1.0));
    }
    fragColor = col;
}
