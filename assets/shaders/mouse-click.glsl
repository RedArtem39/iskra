// Волна от клика ЛКМ: вспышка, кольцо и лёгкое преломление текста.
// iMouseClicks[i]: xy место, z время клика. Хранятся четыре последних.
const float LIFE = 0.55;
const float RADIUS = 110.0;  // докуда доходит кольцо, пикселей
const float BEND = 6.0;      // сила преломления
const vec3 COLOR = vec3(0.55, 0.80, 1.00);

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 shift = vec2(0.0);
    float glow = 0.0;
    for (int i = 0; i < 4; i++) {
        vec4 c = iMouseClicks[i];
        float t = (iTime - c.z) / LIFE;
        if (t < 0.0 || t >= 1.0) continue;
        vec2 d = fragCoord - c.xy;
        float r = length(d);
        float fade = (1.0 - t) * (1.0 - t);
        float x = (r - RADIUS * (1.0 - pow(1.0 - t, 3.0))) / mix(4.0, 11.0, t);
        float ring = exp(-x * x) * fade;
        shift += d / max(r, 1.0) * x * ring * BEND;
        glow += ring * 0.6 + exp(-r * r / 160.0) * fade * fade * 0.7;
    }
    glow = min(glow, 1.0);
    vec4 col = texture(iChannel0, (fragCoord - shift) / iResolution.xy);
    col.rgb += COLOR * glow;
    col.a = max(col.a, glow);
    fragColor = col;
}
