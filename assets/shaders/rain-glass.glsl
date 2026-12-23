// Капли на стекле: ползут вниз и преломляют то, что под ними.
const float CELL = 90.0;     // размер сетки капель
const float BEND = 22.0;

float hash(vec2 p) { return fract(sin(dot(p, vec2(41.3, 289.1))) * 45758.5453); }

vec3 layer(vec2 frag, float cell, float seed) {
    vec2 size = vec2(cell, cell * 2.6);
    vec2 p = frag;
    float column = floor(p.x / size.x);
    p.y -= iTime * (14.0 + 26.0 * hash(vec2(column, seed)));
    p.y += hash(vec2(column, seed + 3.0)) * size.y;
    vec2 id = floor(p / size);
    vec2 f = p - (id + 0.5) * size;
    float h = hash(id + seed);
    if (h < 0.45) return vec3(0.0);
    f.x -= (hash(id + seed + 5.0) - 0.5) * size.x * 0.5 + sin(p.y * 0.03 + h * 6.28) * 3.0;
    float r = cell * (0.05 + 0.07 * h);
    // Сверху капля вытянута
    vec2 q = f / r;
    if (q.y < 0.0) q.y *= 0.62;
    float d = length(q);
    float drop = smoothstep(1.0, 0.75, d);
    return vec3(q * drop, drop);
}
void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec3 a = layer(fragCoord, CELL, 1.0);
    vec3 b = layer(fragCoord + 31.0, CELL * 0.55, 7.0);
    vec3 w = a.z > b.z ? a : b;
    vec4 col = texture(iChannel0, (fragCoord - w.xy * BEND) / iResolution.xy);
    float rim = w.z * smoothstep(0.45, 1.0, length(w.xy));
    float shine = w.z * smoothstep(0.45, 0.0, distance(w.xy, vec2(-0.35, -0.4)));
    float light = rim * 0.10 + shine * 0.45;
    col.rgb += vec3(0.8, 0.9, 1.0) * light;
    col.a = max(col.a, min(light + w.z * 0.06, 1.0));
    fragColor = col;
}
