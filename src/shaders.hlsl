// Один шейдер на всё: прямоугольники, глифы, рамки, подчёркивания, картинки, шлейф курсора.
cbuffer Frame : register(b0) { float2 view; float contrast; float light_contrast; float4 gamma; };
Texture2D atlas : register(t0);
Texture2D image : register(t1);
SamplerState linear_clamp : register(s0);
struct In { float4 rect : RECT; float4 uv : UV; float4 color : COLOR; float4 extra : EXTRA; uint kind : KIND; uint id : SV_VertexID; };
struct V { float4 pos : SV_Position; float2 px : PX; float2 uv : TEXCOORD; nointerpolation float4 rect : RECT; nointerpolation float4 color : COLOR; nointerpolation float4 extra : EXTRA; nointerpolation float4 quad : QUAD; nointerpolation uint kind : KIND; };
V vs(In i) {
    V o;
    float2 c = float2(i.id & 1, i.id >> 1);
    float2 p = i.rect.xy + c * i.rect.zw;
    o.pos = float4(p / view * float2(2, -2) + float2(-1, 1), 0, 1);
    o.px = p; o.uv = i.uv.xy + c * i.uv.zw; o.rect = i.rect; o.color = i.color; o.extra = i.extra; o.quad = i.uv; o.kind = i.kind;
    return o;
}
float rounded(float2 p, float2 half_size, float4 r) {
    float k = p.x < 0 ? (p.y < 0 ? r.x : r.w) : (p.y < 0 ? r.y : r.z);
    float2 q = abs(p) - half_size + k;
    return min(max(q.x, q.y), 0) + length(max(q, 0)) - k;
}
float edge(float2 p, float2 a, float2 b) { float2 d = b - a; return dot(p - a, float2(d.y, -d.x)) / max(length(d), 1e-3); }
float4 ps(V i) : SV_Target {
    float4 c = i.color;
    [branch] switch (i.kind) {
    case 0: break;                                              // сплошной
    case 1: {                                                   // глиф, поправка яркости как у DirectWrite
        float a = atlas.Load(int3(i.uv, 0)).a;
        float lum = dot(c.rgb, float3(0.30, 0.59, 0.11));
        float k = contrast * saturate(lum * -4 + 3) ;
        a = a * (k + 1) / (a * k + 1);
        a = saturate(a + a * (1 - a) * ((gamma.x * lum + gamma.y) * a + (gamma.z * lum + gamma.w)));
        c.a *= a; break; }
    case 2: return atlas.Load(int3(i.uv, 0)) * c.a;             // цветной глиф
    case 3: {                                                   // скруглённый прямоугольник: quad = радиусы, extra.x = рамка, extra.y = размытие края
        float d = rounded(i.px - i.rect.xy - i.rect.zw / 2, i.rect.zw / 2 - i.extra.y, i.quad);
        float a = i.extra.y > 0 ? 1 - smoothstep(-i.extra.y, i.extra.y, d) : saturate(0.5 - d);
        if (i.extra.x > 0) a *= saturate(d + i.extra.x + 0.5);
        c.a *= a; break; }
    case 4: {                                                   // волна: extra = период, толщина
        float2 p = i.px - i.rect.xy;
        float h = (i.rect.w - i.extra.y) / 2 - 0.5;
        float w = 6.2831853 / i.extra.x;
        float s = sin(i.px.x * w), g = cos(i.px.x * w) * w * h;
        float d = abs(p.y - i.rect.w / 2 - s * h) / sqrt(1 + g * g);
        c.a *= saturate(i.extra.y / 2 + 0.5 - d); break; }
    case 5: c.a *= frac(i.px.x / i.extra.x) < i.extra.y; break; // точки и штрихи
    case 6: { float4 t = image.Sample(linear_clamp, i.uv); c.a *= t.a; c.rgb *= t.rgb; break; }
    case 7: {                                                   // выпуклый четырёхугольник: углы в quad и extra
        float d = max(max(edge(i.px, i.quad.xy, i.quad.zw), edge(i.px, i.quad.zw, i.extra.xy)), max(edge(i.px, i.extra.xy, i.extra.zw), edge(i.px, i.extra.zw, i.quad.xy)));
        c.a *= saturate(0.5 + d * -1); break; }
    case 8: return image.Sample(linear_clamp, i.uv) * c.a;      // уже умножено на альфу
    case 9: {                                                   // квадрат выбора цвета: насыщенность по x, яркость по y
        float2 q = (i.px - i.rect.xy) / i.rect.zw;
        c.rgb = lerp(float3(1, 1, 1), c.rgb, q.x) * (1 - q.y); break; }
    case 10: { float h = (i.px.x - i.rect.x) / i.rect.z * 6; c.rgb = saturate(float3(abs(h - 3) - 1, 2 - abs(h - 2), 2 - abs(h - 4))); break; }
    }
    return float4(c.rgb * c.a, c.a);
}

// Полноэкранный треугольник для фильтров
struct Full { float4 pos : SV_Position; float2 uv : TEXCOORD; };
Full full(uint id : SV_VertexID) {
    Full o; o.uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(o.uv * float2(2, -2) + float2(-1, 1), 0, 1);
    return o;
}
cbuffer Blur : register(b1) { float2 half_px; float2 pad; };
Texture2D src : register(t0);
float4 down(Full i) : SV_Target {
    float4 s = src.Sample(linear_clamp, i.uv) * 4;
    s += src.Sample(linear_clamp, i.uv - half_px) + src.Sample(linear_clamp, i.uv + half_px);
    s += src.Sample(linear_clamp, i.uv + float2(half_px.x, -half_px.y)) + src.Sample(linear_clamp, i.uv + float2(-half_px.x, half_px.y));
    return s / 8;
}
float4 up(Full i) : SV_Target {
    float2 h = half_px;
    float4 s = src.Sample(linear_clamp, i.uv + float2(-h.x * 2, 0)) + src.Sample(linear_clamp, i.uv + float2(h.x * 2, 0));
    s += src.Sample(linear_clamp, i.uv + float2(0, h.y * 2)) + src.Sample(linear_clamp, i.uv + float2(0, -h.y * 2));
    s += 2 * (src.Sample(linear_clamp, i.uv + float2(-h.x, h.y)) + src.Sample(linear_clamp, i.uv + h) + src.Sample(linear_clamp, i.uv + float2(h.x, -h.y)) + src.Sample(linear_clamp, i.uv - h));
    return s / 12;
}
