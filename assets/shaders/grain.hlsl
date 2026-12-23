// Плёночное зерно и лёгкая виньетка.
Texture2D shaderTexture : register(t0);
SamplerState samplerState : register(s0);
cbuffer PixelShaderSettings : register(b0) { float Time; float Scale; float2 Resolution; float4 Background; };

float4 main(float4 pos : SV_POSITION, float2 uv : TEXCOORD) : SV_TARGET {
    float4 c = shaderTexture.Sample(samplerState, uv);
    float n = frac(sin(dot(floor(pos.xy) + floor(Time * 24) * 7.13, float2(12.9898, 78.233))) * 43758.5453) - 0.5;
    float2 p = uv - 0.5;
    c.rgb = (c.rgb + n * 0.05 * c.a) * (1 - dot(p, p) * 0.45);
    return c;
}
