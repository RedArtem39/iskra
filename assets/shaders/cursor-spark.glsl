// Искры из курсора при перемещении. GLSL с mainImage: подходят шейдеры Ghostty и многие с Shadertoy.
float hash(float n) { return fract(sin(n * 127.1) * 43758.5453); }

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec4 col = texture(iChannel0, fragCoord / iResolution.xy);
    float t = iTime - iTimeCursorChange;
    const float LIFE = 0.45;
    if (t < LIFE) {
        vec2 c = iCurrentCursor.xy + vec2(iCurrentCursor.z * 0.5, -iCurrentCursor.w * 0.5);
        float glow = 0.0;
        for (int i = 0; i < 14; i++) {
            float k = float(i) + floor(iTimeCursorChange * 60.0);
            float a = hash(k) * 6.2831853;
            float v = 30.0 + 70.0 * hash(k + 3.7);
            vec2 p = c + vec2(cos(a), sin(a)) * v * t + vec2(0.0, 160.0 * t * t);
            glow += 1.6 / (1.0 + dot(fragCoord - p, fragCoord - p));
        }
        glow = min(glow, 1.0) * (1.0 - t / LIFE);
        col.rgb += iCurrentCursorColor.rgb * glow;
        col.a = max(col.a, glow);
    }
    fragColor = col;
}
