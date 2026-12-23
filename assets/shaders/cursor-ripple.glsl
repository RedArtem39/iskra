// Круги на воде от курсора: волна преломляет текст и слегка светится.
const float LIFE = 0.7;
const float SPEED = 260.0;   // пикселей в секунду
const float BEND = 5.0;      // сила преломления

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    float t = iTime - iTimeCursorChange;
    vec2 c = iCurrentCursor.xy + vec2(iCurrentCursor.z, -iCurrentCursor.w) * 0.5;
    vec2 d = fragCoord - c;
    float r = length(d);
    float fade = clamp(1.0 - t / LIFE, 0.0, 1.0);
    fade = fade * fade;
    float x = (r - SPEED * t) / 14.0;
    float ring = exp(-x * x) * fade;
    vec2 shift = d / max(r, 1.0) * sin(x * 2.5) * ring * BEND;
    vec4 col = texture(iChannel0, (fragCoord - shift) / iResolution.xy);
    float glow = ring * 0.16;
    col.rgb += iCurrentCursorColor.rgb * glow;
    col.a = max(col.a, glow);
    fragColor = col;
}
