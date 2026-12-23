// Снег в несколько слоёв. Идёт позади текста: яркие буквы его закрывают.
const float AMOUNT = 0.8;    // яркость
const float SPEED = 1.0;

float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec4 col = texture(iChannel0, fragCoord / iResolution.xy);
    float snow = 0.0;
    for (int i = 0; i < 5; i++) {
        float n = float(i);
        float cell = 150.0 - n * 22.0;                     // дальние слои мельче
        float size = 3.4 - n * 0.5;
        vec2 p = fragCoord;
        p.y -= iTime * SPEED * (62.0 - n * 9.0);
        p.x += sin(iTime * 0.35 + n * 1.7) * 22.0 + n * 53.0;
        vec2 id = floor(p / cell);
        vec2 at = vec2(hash(id + n), hash(id + n + 9.3)) * 0.7 + 0.15;
        at.x += sin(iTime * (0.6 + hash(id) * 0.8) + hash(id + 4.0) * 6.28) * 0.1;
        float dist = distance(p, (id + at) * cell);
        snow += smoothstep(size, size * 0.25, dist) * (0.85 - n * 0.13);
    }
    float text = clamp(max(col.r, max(col.g, col.b)) * 1.4 - 0.25, 0.0, 1.0);
    snow = min(snow, 1.0) * AMOUNT * (1.0 - text);
    fragColor = vec4(col.rgb + vec3(0.92, 0.96, 1.0) * snow * (1.0 - col.rgb), max(col.a, snow));
}
