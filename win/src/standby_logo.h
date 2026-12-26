#pragma once

#include <windows.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>

namespace yori_standby {

struct Glyph5x7 {
    char ch;
    uint8_t rows[7]; // top 5 bits (bit 4 = leftmost pixel)
};

static const Glyph5x7 kGlyphs[] = {
    {'A', {0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11}},
    {'B', {0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E}},
    {'C', {0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E}},
    {'E', {0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F}},
    {'F', {0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10}},
    {'G', {0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F}},
    {'I', {0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E}},
    {'M', {0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11}},
    {'N', {0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11}},
    {'O', {0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E}},
    {'R', {0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11}},
    {'S', {0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E}},
    {'T', {0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04}},
    {'U', {0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E}},
    {'W', {0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11}},
    {'Y', {0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04}},
    {' ', {0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00}},
};

static const uint8_t* FindGlyph(char ch) {
    for (size_t i = 0; i < sizeof(kGlyphs) / sizeof(kGlyphs[0]); ++i) {
        if (kGlyphs[i].ch == ch) return kGlyphs[i].rows;
    }
    return nullptr;
}

static inline float Clamp01(float v) {
    return v < 0.0f ? 0.0f : (v > 1.0f ? 1.0f : v);
}

static inline uint8_t ClampU8(int v) {
    return v < 0 ? 0 : (v > 255 ? 255 : (uint8_t)v);
}

static inline void BlendRGB(float& dr, float& dg, float& db, float sr, float sg, float sb, float a) {
    float sa = Clamp01(a);
    if (sa <= 0.0f) return;
    dr = dr * (1.0f - sa) + sr * sa;
    dg = dg * (1.0f - sa) + sg * sa;
    db = db * (1.0f - sa) + sb * sa;
}

static void DrawTextRGB(
    uint8_t* rgb, uint32_t w, uint32_t h,
    const char* text, float centerY, int scale, int letterGap,
    uint8_t cr, uint8_t cg, uint8_t cb)
{
    size_t len = strlen(text);
    if (len == 0 || scale < 1) return;

    int glyphW = 5 * scale;
    int glyphH = 7 * scale;
    int step = glyphW + letterGap;
    int totalW = (int)len * step - letterGap;
    int startX = ((int)w - totalW) / 2;
    int startY = (int)(centerY - glyphH * 0.5f);

    for (size_t i = 0; i < len; ++i) {
        const uint8_t* rows = FindGlyph(text[i]);
        if (!rows) continue;
        int gx = startX + (int)i * step;
        for (int ry = 0; ry < 7; ++ry) {
            uint8_t bits = rows[ry];
            for (int rx = 0; rx < 5; ++rx) {
                if ((bits & (1u << (4 - rx))) == 0) continue;
                int px0 = gx + rx * scale;
                int py0 = startY + ry * scale;
                for (int dy = 0; dy < scale; ++dy) {
                    int py = py0 + dy;
                    if (py < 0 || py >= (int)h) continue;
                    uint8_t* rowPtr = rgb + (size_t)py * (size_t)w * 3u;
                    for (int dx = 0; dx < scale; ++dx) {
                        int px = px0 + dx;
                        if (px < 0 || px >= (int)w) continue;
                        rowPtr[(size_t)px * 3u + 0] = cr;
                        rowPtr[(size_t)px * 3u + 1] = cg;
                        rowPtr[(size_t)px * 3u + 2] = cb;
                    }
                }
            }
        }
    }
}

// Render YoriCamera standby RGB24 image (size = w * h * 3)
static uint8_t* RenderStandbyRGB24(uint32_t w, uint32_t h) {
    uint8_t* rgb = (uint8_t*)malloc((size_t)w * (size_t)h * 3u);
    if (!rgb) return nullptr;

    float minDim = (float)(w < h ? w : h);
    float cx = (float)w * 0.5f;
    float cy = (float)h * 0.42f;
    float emblemS = minDim * 0.30f;

    float tileR = 0.46f * emblemS;
    float outerR = 0.295f * emblemS;
    float outerHalfW = 0.025f * emblemS;
    float innerR = 0.172f * emblemS;
    float innerHalfW = 0.0155f * emblemS;
    float coreR = 0.078f * emblemS;
    float pipX = cx + 0.255f * emblemS;
    float pipY = cy - 0.255f * emblemS;
    float pipR = 0.043f * emblemS;
    float vignetteRadius = (float)(w > h ? w : h) * 0.62f;

    for (uint32_t y = 0; y < h; ++y) {
        uint8_t* row = rgb + (size_t)y * (size_t)w * 3u;
        float py = (float)y + 0.5f;
        float dy = py - cy;
        float vdy = py - (float)h * 0.5f;

        for (uint32_t x = 0; x < w; ++x) {
            float px = (float)x + 0.5f;
            float dx = px - cx;
            float vdx = px - cx;

            // Subtle Carbon Dark radial studio vignette
            float vdist = sqrtf(vdx * vdx + vdy * vdy) / vignetteRadius;
            float vig = Clamp01(1.0f - vdist * vdist * 0.45f);
            float r = 20.0f + 11.0f * vig;
            float g = 23.0f + 13.0f * vig;
            float b = 29.0f + 16.0f * vig;

            float dist = sqrtf(dx * dx + dy * dy);
            if (dist < tileR + 4.0f) {
                // Soft dark lens medallion backdrop
                float aTile = Clamp01(0.5f - (dist - tileR));
                if (aTile > 0.0f) {
                    BlendRGB(r, g, b, 27.0f, 31.0f, 40.0f, aTile);
                    float aRim = Clamp01(0.5f - (fabsf(dist - tileR) - 0.9f));
                    if (aRim > 0.0f) {
                        BlendRGB(r, g, b, 58.0f, 65.0f, 80.0f, aRim * 0.85f);
                    }
                }

                // Outer white lens housing ring
                float aOuter = Clamp01(0.5f - (fabsf(dist - outerR) - outerHalfW));
                if (aOuter > 0.0f) {
                    BlendRGB(r, g, b, 255.0f, 255.0f, 255.0f, aOuter);
                }

                // Inner silver aperture ring
                float aInner = Clamp01(0.5f - (fabsf(dist - innerR) - innerHalfW));
                if (aInner > 0.0f) {
                    BlendRGB(r, g, b, 208.0f, 209.0f, 210.0f, aInner);
                }

                // Electric Blue optical core (#3E6AE1) with subtle optical highlight
                float aCore = Clamp01(0.5f - (dist - coreR));
                if (aCore > 0.0f) {
                    float hdx = dx + coreR * 0.35f;
                    float hdy = dy + coreR * 0.35f;
                    float sheen = Clamp01(1.0f - sqrtf(hdx * hdx + hdy * hdy) / (coreR * 1.15f));
                    BlendRGB(
                        r, g, b,
                        62.0f + 45.0f * sheen,
                        106.0f + 41.0f * sheen,
                        225.0f + 30.0f * sheen,
                        aCore);
                }

                // Top-right Electric Blue live pip
                float pdx = px - pipX;
                float pdy = py - pipY;
                float aPip = Clamp01(0.5f - (sqrtf(pdx * pdx + pdy * pdy) - pipR));
                if (aPip > 0.0f) {
                    BlendRGB(r, g, b, 62.0f, 106.0f, 225.0f, aPip);
                }
            }

            row[(size_t)x * 3u + 0] = ClampU8((int)(r + 0.5f));
            row[(size_t)x * 3u + 1] = ClampU8((int)(g + 0.5f));
            row[(size_t)x * 3u + 2] = ClampU8((int)(b + 0.5f));
        }
    }

    int titleScale = (int)(minDim / 180.0f + 0.5f);
    if (titleScale < 2) titleScale = 2;
    int titleGap = titleScale * 3;
    DrawTextRGB(rgb, w, h, "YORICAMERA", (float)h * 0.65f, titleScale, titleGap, 244, 245, 247);

    int subScale = (int)(minDim / 360.0f + 0.5f);
    if (subScale < 1) subScale = 1;
    int subGap = subScale * 2;
    DrawTextRGB(rgb, w, h, "WAITING FOR USB CAMERA", (float)h * 0.73f, subScale, subGap, 142, 147, 156);

    return rgb;
}

struct CachedFrame {
    SRWLOCK lock = SRWLOCK_INIT;
    uint32_t w = 0;
    uint32_t h = 0;
    uint8_t* nv12 = nullptr;
    uint8_t* rgb32 = nullptr;
};

static CachedFrame g_cache;

static bool EnsureCacheLocked(uint32_t w, uint32_t h) {
    if (g_cache.w == w && g_cache.h == h && g_cache.nv12 && g_cache.rgb32) {
        return true;
    }

    uint8_t* rgb24 = RenderStandbyRGB24(w, h);
    if (!rgb24) return false;

    size_t ySize = (size_t)w * (size_t)h;
    size_t nv12Size = ySize * 3u / 2u;
    size_t rgb32Size = ySize * 4u;

    uint8_t* nv12 = (uint8_t*)malloc(nv12Size);
    uint8_t* rgb32 = (uint8_t*)malloc(rgb32Size);
    if (!nv12 || !rgb32) {
        free(rgb24);
        if (nv12) free(nv12);
        if (rgb32) free(rgb32);
        return false;
    }

    // Populate Y plane & BGRA32
    uint8_t* yPlane = nv12;
    for (uint32_t y = 0; y < h; ++y) {
        const uint8_t* srcRow = rgb24 + (size_t)y * (size_t)w * 3u;
        uint8_t* yRow = yPlane + (size_t)y * (size_t)w;
        uint8_t* bRow = rgb32 + (size_t)y * (size_t)w * 4u;
        for (uint32_t x = 0; x < w; ++x) {
            int R = srcRow[(size_t)x * 3u + 0];
            int G = srcRow[(size_t)x * 3u + 1];
            int B = srcRow[(size_t)x * 3u + 2];
            int Y = 16 + ((66 * R + 129 * G + 25 * B + 128) >> 8);
            yRow[x] = ClampU8(Y);
            bRow[(size_t)x * 4u + 0] = (uint8_t)B;
            bRow[(size_t)x * 4u + 1] = (uint8_t)G;
            bRow[(size_t)x * 4u + 2] = (uint8_t)R;
            bRow[(size_t)x * 4u + 3] = 255;
        }
    }

    // Populate interleaved UV plane (2x2 box-averaged BT.601 limited range)
    uint8_t* uvPlane = nv12 + ySize;
    for (uint32_t y = 0; y < h; y += 2) {
        const uint8_t* r0 = rgb24 + (size_t)y * (size_t)w * 3u;
        const uint8_t* r1 = rgb24 + (size_t)(y + 1 < h ? y + 1 : y) * (size_t)w * 3u;
        uint8_t* uvRow = uvPlane + (size_t)(y / 2) * (size_t)w;
        for (uint32_t x = 0; x + 1 < w; x += 2) {
            int R = (r0[x * 3 + 0] + r0[(x + 1) * 3 + 0] + r1[x * 3 + 0] + r1[(x + 1) * 3 + 0] + 2) >> 2;
            int G = (r0[x * 3 + 1] + r0[(x + 1) * 3 + 1] + r1[x * 3 + 1] + r1[(x + 1) * 3 + 1] + 2) >> 2;
            int B = (r0[x * 3 + 2] + r0[(x + 1) * 3 + 2] + r1[x * 3 + 2] + r1[(x + 1) * 3 + 2] + 2) >> 2;
            int U = 128 + ((-38 * R - 74 * G + 112 * B + 128) >> 8);
            int V = 128 + ((112 * R - 94 * G - 18 * B + 128) >> 8);
            uvRow[x + 0] = ClampU8(U);
            uvRow[x + 1] = ClampU8(V);
        }
    }

    free(rgb24);
    if (g_cache.nv12) free(g_cache.nv12);
    if (g_cache.rgb32) free(g_cache.rgb32);
    g_cache.w = w;
    g_cache.h = h;
    g_cache.nv12 = nv12;
    g_cache.rgb32 = rgb32;
    return true;
}

static inline void FillStandbyNV12(uint8_t* dst, LONG pitch, uint32_t w, uint32_t h) {
    AcquireSRWLockExclusive(&g_cache.lock);
    bool ok = EnsureCacheLocked(w, h);
    if (ok && g_cache.nv12) {
        const uint8_t* srcY = g_cache.nv12;
        const uint8_t* srcUV = g_cache.nv12 + (size_t)w * (size_t)h;
        for (uint32_t row = 0; row < h; ++row) {
            memcpy(dst + (size_t)row * (size_t)pitch, srcY + (size_t)row * (size_t)w, w);
        }
        uint8_t* dstUV = dst + (size_t)h * (size_t)pitch;
        for (uint32_t row = 0; row < h / 2; ++row) {
            memcpy(dstUV + (size_t)row * (size_t)pitch, srcUV + (size_t)row * (size_t)w, w);
        }
        ReleaseSRWLockExclusive(&g_cache.lock);
        return;
    }
    ReleaseSRWLockExclusive(&g_cache.lock);

    // OOM fallback: solid Carbon Dark (#171A20)
    for (uint32_t row = 0; row < h; ++row) {
        memset(dst + (size_t)row * (size_t)pitch, 39, w);
    }
    uint8_t* uvDst = dst + (size_t)h * (size_t)pitch;
    for (uint32_t row = 0; row < h / 2; ++row) {
        memset(uvDst + (size_t)row * (size_t)pitch, 128, w);
    }
}

static inline void FillStandbyRGB32(uint8_t* dst, LONG pitch, uint32_t w, uint32_t h) {
    AcquireSRWLockExclusive(&g_cache.lock);
    bool ok = EnsureCacheLocked(w, h);
    if (ok && g_cache.rgb32) {
        for (uint32_t row = 0; row < h; ++row) {
            memcpy(dst + (size_t)row * (size_t)pitch, g_cache.rgb32 + (size_t)row * (size_t)w * 4u, (size_t)w * 4u);
        }
        ReleaseSRWLockExclusive(&g_cache.lock);
        return;
    }
    ReleaseSRWLockExclusive(&g_cache.lock);

    for (uint32_t row = 0; row < h; ++row) {
        uint8_t* line = dst + (size_t)row * (size_t)pitch;
        for (uint32_t x = 0; x < w; ++x) {
            line[x * 4 + 0] = 32;
            line[x * 4 + 1] = 26;
            line[x * 4 + 2] = 23;
            line[x * 4 + 3] = 255;
        }
    }
}

} // namespace yori_standby
