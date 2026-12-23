// Роза: алый край, вверх уходит в розово-сиреневый.
// Цвета: matugen, схема fruit-salad, край из content, по фото красного клёна в тумане.
Texture2D shaderTexture : register(t0);
SamplerState samplerState : register(s0);
cbuffer PixelShaderSettings : register(b0) { float Time; float Scale; float2 Resolution; float4 Background; };

static const float STRENGTH = 0.46;
static const float SPEED = 0.12;
static const float3 LOW = float3(1.000, 0.333, 0.235);   // #ff553c
static const float3 HIGH = float3(0.553, 0.263, 0.498);   // #8d437f

float hash(float2 p) { return frac(sin(dot(p, float2(127.1, 311.7))) * 43758.5453); }
float noise(float2 p) {
    float2 i = floor(p), f = frac(p);
    f = f * f * (3 - 2 * f);
    return lerp(lerp(hash(i), hash(i + float2(1, 0)), f.x), lerp(hash(i + float2(0, 1)), hash(i + 1), f.x), f.y);
}
float4 main(float4 pos : SV_POSITION, float2 uv : TEXCOORD) : SV_TARGET {
    float4 c = shaderTexture.Sample(samplerState, uv);
    float t = Time * SPEED;
    float x = uv.x * Resolution.x / Resolution.y;
    float3 sky = 0;
    [unroll] for (int i = 0; i < 3; i++) {
        float edge = 0.62 - i * 0.13 + 0.16 * (noise(float2(x * 1.3 + t * (1 + i * 0.4), i * 7 + t * 0.5)) - 0.5) * 2;
        float up = edge - uv.y;                                       // высота над нижним краем занавеса
        float rays = 0.45 + 0.55 * noise(float2(x * 16 + i * 31 + t * 3, t * 2 + i));
        float k = smoothstep(-0.03, 0.03, up) * exp(-max(up, 0) * 4.5) * rays;
        sky += lerp(LOW, HIGH, saturate(up * 2.6 + i * 0.15)) * k;
    }
    float text = saturate(max(c.r, max(c.g, c.b)) * 1.5 - 0.3);
    sky *= STRENGTH * (1 - text);
    c.rgb += sky;
    c.a = saturate(max(c.a, max(sky.r, max(sky.g, sky.b))));
    return c;
}
