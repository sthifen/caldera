#include "platform/ui_renderer.h"
#include "artwork.h"
#include "caldera.h"
#include "gfx_backend.h"
#include "platform/system.h"
#include "services/i18n.h"
#include <SDL.h>
#include <SDL_ttf.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#define CALDERA_ART 40
static const int sizes[] = {24, 26, 28, 30, 32, 36, 40, 44, 72};
typedef struct glyph {
    uint32_t code;
    int size, w, h, advance, left, top;
    sl_gfx_texture *texture;
    uint64_t used;
} glyph;
struct sl_ui_renderer {
    sl_gfx *renderer;
    TTF_Font *fonts[3][9];
    glyph cache[512];
    uint64_t tick;
    sl_gfx_texture *backdrop, *outline, *overlay;
    sl_ui_model *base_ui;
    sl_artwork *artwork;
    sl_caldera *caldera;
    struct {
        uint32_t appid;
        sl_caldera_art kind;
        uint64_t used, ready_at;
        sl_gfx_texture *texture;
    } cal_art[CALDERA_ART];
    sl_gfx_texture *cal_soft; /* Caja difusa blanca: sombras y brillo en un solo quad. */
    uint32_t cal_hero_now, cal_hero_before, cal_hero_shown;
    uint64_t cal_hero_at;
    float cal_cfg_scroll; /* Desplazamiento de la hoja de Ajustes (filas). */
    struct {
        uint64_t id, used, ready_at;
        sl_gfx_texture *texture, *blurred, *grayscale;
        int w, h;
    } covers[8];
    float text_alpha;
    bool painted, focus_valid;
    sl_page page;
    int focus_id;
    uint64_t focus_at, title_at, title_host;
    int title_focus;
    char title_text[512];
    struct {
        uint64_t id, used;
        int language;
        char name[512];
    } titles[16];
    sl_gfx_frect focus_from, focus_to, focus_box;
};
/* Paleta Caldera: azul noche con acento azul (menú de stream, diálogos y ajustes). */
static sl_gfx_color bg = {12, 18, 28, 255}, panel = {22, 31, 46, 255},
                    accent = {26, 159, 255, 255}, fg = {239, 242, 246, 255},
                    muted = {170, 184, 202, 255}, green = {120, 214, 120, 255},
                    amber = {241, 190, 104, 255}, violet = {150, 170, 255, 255},
                    coral = {239, 130, 130, 255};
static void rect(sl_gfx *r, sl_gfx_rect box, sl_gfx_color c) {
    sl_gfx_draw_color(r, c.r, c.g, c.b, c.a);
    sl_gfx_fill(r, &box);
}
static void rounded(sl_gfx *r, sl_gfx_rect b, int radius, sl_gfx_color c) {
    rect(r, (sl_gfx_rect){b.x, b.y + radius, b.w, b.h - 2 * radius}, c);
    for (int y = 0; y < radius; ++y) {
        float dy = radius - y - .5f;
        float edge = radius - sqrtf(radius * radius - dy * dy);
        int inset = (int)edge;
        sl_gfx_draw_color(r, c.r, c.g, c.b, c.a);
        sl_gfx_line(r, b.x + inset + 1, b.y + y, b.x + b.w - inset - 2, b.y + y);
        sl_gfx_line(r, b.x + inset + 1, b.y + b.h - y - 1, b.x + b.w - inset - 2,
                    b.y + b.h - y - 1);
        sl_gfx_draw_color(r, c.r, c.g, c.b, (Uint8)(c.a * (1.f - edge + inset)));
        sl_gfx_point(r, b.x + inset, b.y + y);
        sl_gfx_point(r, b.x + b.w - inset - 1, b.y + y);
        sl_gfx_point(r, b.x + inset, b.y + b.h - y - 1);
        sl_gfx_point(r, b.x + b.w - inset - 1, b.y + b.h - y - 1);
    }
}
static float ease(uint64_t elapsed, float duration) {
    float t = elapsed / duration;
    if (t >= 1.f)
        return 1.f;
    float remaining = 1.f - t;
    return 1.f - remaining * remaining * remaining;
}
static sl_gfx_color mix(sl_gfx_color a, sl_gfx_color b, float t) {
    return (sl_gfx_color){a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t,
                          a.a + (b.a - a.a) * t};
}
static void line(sl_gfx *r, int x1, int y1, int x2, int y2, sl_gfx_color c) {
    sl_gfx_draw_color(r, c.r, c.g, c.b, c.a);
    sl_gfx_line(r, x1, y1, x2, y2);
    sl_gfx_line(r, x1, y1 + 1, x2, y2 + 1);
}
static void play_icon(sl_gfx *r, int x, int y, int size, sl_gfx_color color) {
    sl_gfx_draw_color(r, color.r, color.g, color.b, color.a);
    for (int i = 0; i < size; ++i) {
        int half = (size - i) / 2;
        sl_gfx_line(r, x + i, y - half, x + i, y + half);
    }
}
static void monitor(sl_gfx *r, int x, int y, int size, sl_gfx_color color) {
    rounded(r, (sl_gfx_rect){x, y, size, size * 2 / 3}, 6, color);
    rounded(r, (sl_gfx_rect){x + 2, y + 2, size - 4, size * 2 / 3 - 4}, 4,
            (sl_gfx_color){26, 40, 55, 255});
    line(r, x + size / 2, y + size * 2 / 3, x + size / 2, y + size * 2 / 3 + 7, color);
    line(r, x + size / 2 - 9, y + size * 2 / 3 + 8, x + size / 2 + 9, y + size * 2 / 3 + 8, color);
}
extern const unsigned char nsl_background[];
extern const size_t nsl_background_size;
static sl_gfx_texture *make_backdrop(sl_gfx *r) {
    SDL_Surface *s =
        SDL_LoadBMP_RW(SDL_RWFromConstMem(nsl_background, (int)nsl_background_size), 1);
    if (!s)
        return NULL;
    sl_gfx_texture *texture = sl_gfx_from_surface(r, s);
    SDL_FreeSurface(s);
    return texture;
}
static sl_gfx_texture *make_outline(sl_gfx *r) {
    SDL_Surface *s = SDL_CreateRGBSurfaceWithFormat(0, 64, 64, 32, SDL_PIXELFORMAT_RGBA32);
    if (!s)
        return NULL;
    for (int y = 0; y < 64; ++y)
        for (int x = 0; x < 64; ++x) {
            float qx = fabsf(x - 31.5f) - 18.f, qy = fabsf(y - 31.5f) - 18.f;
            float ax = fmaxf(qx, 0), ay = fmaxf(qy, 0);
            float distance = sqrtf(ax * ax + ay * ay) + fminf(fmaxf(qx, qy), 0) - 13.5f;
            float outer = fminf(1, fmaxf(0, .5f - distance));
            float inner = fminf(1, fmaxf(0, .5f - distance - 2));
            Uint8 *p = (Uint8 *)s->pixels + y * s->pitch + x * 4;
            p[0] = p[1] = p[2] = 255;
            p[3] = (Uint8)((outer - inner) * 255);
        }
    sl_gfx_texture *texture = sl_gfx_from_surface(r, s);
    SDL_FreeSurface(s);
    if (texture)
        sl_gfx_texture_blend(texture, SL_GFX_BLEND_ALPHA);
    return texture;
}
static void outline(sl_ui_renderer *r, sl_gfx_rect b) {
    if (!r->outline)
        return;
    sl_gfx_texture_color(r->outline, fg.r, fg.g, fg.b);
    const int source[] = {0, 16, 48, 64};
    int xs[] = {b.x, b.x + 16, b.x + b.w - 16, b.x + b.w};
    int ys[] = {b.y, b.y + 16, b.y + b.h - 16, b.y + b.h};
    for (int y = 0; y < 3; ++y)
        for (int x = 0; x < 3; ++x) {
            if (x == 1 && y == 1)
                continue;
            sl_gfx_rect src = {source[x], source[y], source[x + 1] - source[x],
                               source[y + 1] - source[y]};
            sl_gfx_rect dst = {xs[x], ys[y], xs[x + 1] - xs[x], ys[y + 1] - ys[y]};
            sl_gfx_copy(r->renderer, r->outline, &src, &dst);
        }
}
static void animate_focus(sl_ui_renderer *r, const sl_ui_model *m) {
    bool page_changed = !r->painted || r->page != m->page;
    if (page_changed)
        r->title_focus = 0;
    if (page_changed) {
        r->page = m->page;
        r->focus_valid = false;
    }
    r->painted = true;
    const sl_control *target = NULL;
    for (int i = 0; i < m->layout.count; ++i)
        if (m->layout.controls[i].id == m->focus && !m->layout.controls[i].disabled)
            target = &m->layout.controls[i];
    if (!target) {
        r->focus_valid = false;
        return;
    }
    sl_gfx_frect dest = {(float)target->x, (float)target->y, (float)target->w, (float)target->h};
    if (m->page == SL_HOME || !r->focus_valid) {
        r->focus_from = r->focus_to = r->focus_box = dest;
        r->focus_id = m->focus;
        r->focus_at = m->now;
        r->focus_valid = true;
    } else if (r->focus_id != m->focus || memcmp(&dest, &r->focus_to, sizeof(dest))) {
        r->focus_from = r->focus_box;
        r->focus_to = dest;
        r->focus_id = m->focus;
        r->focus_at = m->now;
    }
    float t = ease(m->now >= r->focus_at ? m->now - r->focus_at : 0, 140);
    r->focus_box = (sl_gfx_frect){r->focus_from.x + (dest.x - r->focus_from.x) * t,
                                  r->focus_from.y + (dest.y - r->focus_from.y) * t,
                                  r->focus_from.w + (dest.w - r->focus_from.w) * t,
                                  r->focus_from.h + (dest.h - r->focus_from.h) * t};
}
static uint32_t utf8(const char **s) {
    const unsigned char *p = (const unsigned char *)*s;
    uint32_t c = *p++;
    int n = 0;
    if (c >= 0xf0) {
        c &= 7;
        n = 3;
    } else if (c >= 0xe0) {
        c &= 15;
        n = 2;
    } else if (c >= 0xc0) {
        c &= 31;
        n = 1;
    }
    for (int i = 0; i < n; ++i) {
        if ((*p & 0xc0) != 0x80) {
            *s = (const char *)p;
            return 0xfffd;
        }
        c = (c << 6) | (*p++ & 63);
    }
    *s = (const char *)p;
    return c;
}
static glyph *get_glyph(sl_ui_renderer *r, uint32_t code, int size) {
    int slot = 0;
    uint64_t oldest = UINT64_MAX;
    for (int i = 0; i < 512; ++i) {
        glyph *g = &r->cache[i];
        if (g->texture && g->code == code && g->size == size) {
            g->used = ++r->tick;
            return g;
        }
        if (g->used < oldest) {
            oldest = g->used;
            slot = i;
        }
    }
    int sz = 0;
    while (sz < 8 && sizes[sz] < size)
        sz++;
    TTF_Font *font = NULL;
    for (int f = 0; f < 3; ++f) {
        if (r->fonts[f][sz] && TTF_GlyphIsProvided32(r->fonts[f][sz], code)) {
            font = r->fonts[f][sz];
            break;
        }
    }
    if (!font)
        font = r->fonts[0][sz];
    if (!font)
        return NULL;
    SDL_Surface *surface = TTF_RenderGlyph32_Blended(font, code, (SDL_Color){255, 255, 255, 255});
    if (!surface)
        return NULL;
    glyph *g = &r->cache[slot];
    sl_gfx_destroy_texture(g->texture);
    *g = (glyph){.code = code, .size = size, .w = surface->w, .h = surface->h, .used = ++r->tick};
    TTF_GlyphMetrics32(font, code, NULL, NULL, NULL, NULL, &g->advance);
    /* Crop transparent font padding, retaining a common baseline across fallback
     * fonts. Point size is not the visible glyph height (notably Switch CJK). */
    SDL_Surface *rgba = SDL_ConvertSurfaceFormat(surface, SDL_PIXELFORMAT_RGBA32, 0);
    if (!rgba) {
        SDL_FreeSurface(surface);
        return NULL;
    }
    int left = rgba->w, right = -1, top = rgba->h, bottom = -1;
    for (int y = 0; y < rgba->h; ++y)
        for (int x = 0; x < rgba->w; ++x) {
            Uint8 *pixel = (Uint8 *)rgba->pixels + y * rgba->pitch + x * 4;
            if (pixel[3]) {
                if (x < left)
                    left = x;
                if (x > right)
                    right = x;
                if (y < top)
                    top = y;
                if (y > bottom)
                    bottom = y;
            }
        }
    sl_gfx_rect crop = right >= left ? (sl_gfx_rect){left, top, right - left + 1, bottom - top + 1}
                                     : (sl_gfx_rect){0, 0, 1, 1};
    g->left = crop.x;
    g->top = crop.y - TTF_FontAscent(font);
    g->w = crop.w;
    g->h = crop.h;
    SDL_Surface *trimmed =
        SDL_CreateRGBSurfaceWithFormat(0, crop.w, crop.h, 32, SDL_PIXELFORMAT_RGBA32);
    if (!trimmed) {
        SDL_FreeSurface(rgba);
        SDL_FreeSurface(surface);
        return NULL;
    }
    SDL_SetSurfaceBlendMode(rgba, SDL_BLENDMODE_NONE);
    SDL_Rect pixel_crop = {crop.x, crop.y, crop.w, crop.h};
    SDL_BlitSurface(rgba, &pixel_crop, trimmed, NULL);
    g->texture = sl_gfx_glyph_surface(r->renderer, trimmed);
    SDL_FreeSurface(trimmed);
    SDL_FreeSurface(rgba);
    SDL_FreeSurface(surface);
    return g;
}
static void draw_text(sl_ui_renderer *r, const char *s, int x, int y, int width, int height,
                      int size, sl_gfx_color color) {
    color.a = (Uint8)(color.a * r->text_alpha);
    int px = x, py = y, line = size + 10;
    while (*s) {
        uint32_t cp = utf8(&s);
        if (cp == '\n') {
            px = x;
            py += line;
            continue;
        }
        glyph *g = get_glyph(r, cp, size);
        if (!g)
            continue;
        if (px + g->advance > x + width) {
            px = x;
            py += line;
        }
        if (py + size > y + height) {
            glyph *dot = get_glyph(r, 0x2026, size);
            if (dot) {
                sl_gfx_texture_color(dot->texture, color.r, color.g, color.b);
                sl_gfx_texture_alpha(dot->texture, color.a);
                sl_gfx_rect dst = {x + width - dot->w, y + height - line + size + dot->top, dot->w,
                                   dot->h};
                sl_gfx_copy(r->renderer, dot->texture, NULL, &dst);
            }
            break;
        }
        sl_gfx_texture_color(g->texture, color.r, color.g, color.b);
        sl_gfx_texture_alpha(g->texture, color.a);
        sl_gfx_rect dst = {px + g->left, py + size + g->top, g->w, g->h};
        sl_gfx_copy(r->renderer, g->texture, NULL, &dst);
        px += g->advance;
    }
}
static int text_width(sl_ui_renderer *r, const char *s, int size) {
    int width = 0;
    while (*s) {
        glyph *g = get_glyph(r, utf8(&s), size);
        if (g)
            width += g->advance;
    }
    return width;
}
static int centered_y(sl_ui_renderer *r, const char *s, int size, int y, int height, int width) {
    int top = 0, bottom = 0, advance = 0, line = 0;
    bool any = false;
    while (*s) {
        uint32_t cp = utf8(&s);
        if (cp == '\n') {
            line += size + 10;
            advance = 0;
            continue;
        }
        glyph *g = get_glyph(r, cp, size);
        if (!g)
            continue;
        if (advance + g->advance > width) {
            if (line + size + 10 >= height)
                break;
            line += size + 10;
            advance = 0;
        }
        if (cp != ' ') {
            if (!any || g->top + line < top)
                top = g->top + line;
            if (!any || g->top + line + g->h > bottom)
                bottom = g->top + line + g->h;
            any = true;
        }
        advance += g->advance;
    }
    return y + (height - (bottom - top)) / 2 - size - top;
}
static const char *localized_title(sl_ui_renderer *r, uint64_t id, const char *fallback) {
    int language = sl_i18n_resolved(), slot = -1;
    for (int i = 0; i < 16; ++i)
        if (r->titles[i].id == id && r->titles[i].language == language) {
            slot = i;
            break;
        }
    if (slot < 0) {
        slot = 0;
        for (int i = 1; i < 16; ++i)
            if (r->titles[i].used < r->titles[slot].used)
                slot = i;
        r->titles[slot].id = id;
        r->titles[slot].language = language;
        r->titles[slot].name[0] = 0;
    }
    r->titles[slot].used = ++r->tick;
    char name[512];
    if (sl_artwork_title(r->artwork, id, language, name, sizeof(name)))
        strcpy(r->titles[slot].name, name);
    return r->titles[slot].name[0] ? r->titles[slot].name : fallback;
}
/* A card title is always one line. Measure visible glyph bounds independently
 * of clipping so neither truncation nor scrolling changes its baseline. */
static void card_title(sl_ui_renderer *r, const char *label, sl_gfx_rect box, sl_gfx_rect viewport,
                       bool focused, const sl_ui_model *m) {
    char text[512];
    snprintf(text, sizeof(text), "%s", label);
    for (char *p = text; *p; ++p)
        if (*p == '\n' || *p == '\r')
            *p = ' ';
    const int size = 30;
    int measured = text_width(r, text, size), top = 0, bottom = 0;
    bool any = false;
    for (const char *p = text; *p;) {
        uint32_t cp = utf8(&p);
        glyph *g = get_glyph(r, cp, size);
        if (g && cp != ' ') {
            if (!any || g->top < top)
                top = g->top;
            if (!any || g->top + g->h > bottom)
                bottom = g->top + g->h;
            any = true;
        }
    }
    float offset = 0.f;
    if (focused) {
        if (r->title_focus != m->focus || r->title_host != m->games_host ||
            strcmp(r->title_text, text) || m->games_dragging ||
            fabsf(m->games_target - m->games_scroll) > .5f) {
            r->title_focus = m->focus;
            r->title_host = m->games_host;
            snprintf(r->title_text, sizeof(r->title_text), "%s", text);
            r->title_at = m->now;
        }
        if (measured > box.w && m->now >= r->title_at) {
            float travel = (measured - box.w) / 30.f; /* 30 pixels / second. */
            float t = fmodf((m->now - r->title_at) / 1000.f, 2.f * travel + 2.4f);
            if (t > 1.2f && t <= 1.2f + travel)
                offset = (t - 1.2f) * 30.f;
            else if (t > 1.2f + travel && t <= 2.4f + travel)
                offset = measured - box.w;
            else if (t > 2.4f + travel)
                offset = (2.4f + 2.f * travel - t) * 30.f;
        }
    }
    sl_gfx_rect clip;
    if (!sl_gfx_intersect(&box, &viewport, &clip))
        return;
    sl_gfx_clip(r->renderer, &clip);
    int baseline = box.y + (box.h - (bottom - top)) / 2 - top;
    bool truncated = !focused && measured > box.w;
    int dots = truncated ? text_width(r, "...", size) : 0;
    int pen = box.x - (int)offset;
    const char *p = text;
    while (*p) {
        glyph *g = get_glyph(r, utf8(&p), size);
        if (!g)
            continue;
        if (truncated && pen + g->advance > box.x + box.w - dots)
            break;
        sl_gfx_texture_color(g->texture, fg.r, fg.g, fg.b);
        sl_gfx_texture_alpha(g->texture, (Uint8)(255 * r->text_alpha));
        sl_gfx_rect dst = {pen + g->left, baseline + g->top, g->w, g->h};
        sl_gfx_copy(r->renderer, g->texture, NULL, &dst);
        pen += g->advance;
    }
    if (truncated) {
        glyph *dot = get_glyph(r, '.', size);
        if (dot) {
            sl_gfx_texture_color(dot->texture, fg.r, fg.g, fg.b);
            sl_gfx_texture_alpha(dot->texture, (Uint8)(255 * r->text_alpha));
            for (int i = 0; i < 3; ++i) {
                sl_gfx_rect dst = {pen + dot->left, baseline + dot->top, dot->w, dot->h};
                sl_gfx_copy(r->renderer, dot->texture, NULL, &dst);
                pen += dot->advance;
            }
        }
    }
    sl_gfx_clip(r->renderer, NULL);
}
static void badge(sl_ui_renderer *r, const char *key, int x, int y, sl_gfx_color ink) {
    sl_gfx_rect b = {x, y, 34, 34};
    rounded(r->renderer, b, 17, ink);
    sl_gfx_color dark = ink.r < 80 ? fg : bg;
    dark.a = ink.a;
    draw_text(r, key, x + (34 - text_width(r, key, 24)) / 2, centered_y(r, key, 24, y, 34, 34), 34,
              44, 24, dark);
}
static void chevron(sl_gfx *r, int x, int y, sl_gfx_color c) {
    sl_gfx_draw_color(r, c.r, c.g, c.b, c.a);
    for (int k = 0; k < 2; ++k) {
        sl_gfx_line(r, x + k, y - 6, x + 6 + k, y);
        sl_gfx_line(r, x + 6 + k, y, x + k, y + 6);
    }
}
static sl_gfx_color action_color(sl_action a) {
    switch (a) {
    case SL_START:
    case SL_RECENT:
    case SL_BACK:
        return green;
    case SL_OPEN_SETTINGS:
    case SL_OPEN_AV_SETTINGS:
    case SL_OPEN_APP_SETTINGS:
    case SL_OPEN_BANDWIDTH:
    case SL_SET_BANDWIDTH:
    case SL_OPEN_QUALITY:
    case SL_SET_QUALITY:
    case SL_OPEN_RESOLUTION:
    case SL_SET_RESOLUTION:
    case SL_OPEN_GUIDE_KEY:
    case SL_SET_GUIDE_KEY:
        return violet;
    case SL_OPEN_MANUAL:
        return amber;
    case SL_OPEN_FORGET:
    case SL_CONFIRM_FORGET:
    case SL_OPEN_END_GAME:
    case SL_CONFIRM_END_GAME:
    case SL_CONFIRM_STOP:
        return coral;
    default:
        return accent;
    }
}
/* Native two-pixel pictograms, sharing the same 28px optical box. */
static void action_icon(sl_gfx *r, sl_action a, int x, int y, sl_gfx_color c) {
    if (a == SL_BACK || a == SL_START || a == SL_RECENT) {
        play_icon(r, x + 7, y + 14, 19, c);
    } else if (a == SL_OPEN_SETTINGS || a == SL_OPEN_APP_SETTINGS || a == SL_OPEN_BANDWIDTH ||
               a == SL_SET_QUALITY) {
        for (int i = 0; i < 3; ++i) {
            int yy = y + 6 + i * 8, xx = x + (i == 1 ? 17 : 9);
            line(r, x + 3, yy, x + 27, yy, c);
            rounded(r, (sl_gfx_rect){xx - 2, yy - 3, 5, 8}, 2, c);
        }
    } else if (a == SL_OPEN_FORGET || a == SL_CONFIRM_FORGET) {
        line(r, x + 4, y + 6, x + 26, y + 6, c);
        line(r, x + 11, y + 2, x + 19, y + 2, c);
        line(r, x + 7, y + 10, x + 9, y + 26, c);
        line(r, x + 23, y + 10, x + 21, y + 26, c);
        line(r, x + 9, y + 26, x + 21, y + 26, c);
    } else if (a == SL_OPEN_END_GAME || a == SL_CONFIRM_END_GAME || a == SL_OPEN_DISCONNECT ||
               a == SL_CONFIRM_STOP || a == SL_CONFIRM_EXIT) {
        line(r, x + 14, y + 2, x + 14, y + 15, c);
        for (int i = 0; i < 25; ++i) {
            float u = (50 + i * 260.f / 25) * 3.14159265f / 180;
            float v = (50 + (i + 1) * 260.f / 25) * 3.14159265f / 180;
            line(r, x + 14 + 11 * sinf(u), y + 15 - 11 * cosf(u), x + 14 + 11 * sinf(v),
                 y + 15 - 11 * cosf(v), c);
        }
    } else if (a == SL_SOUND) {
        line(r, x + 3, y + 10, x + 9, y + 10, c);
        line(r, x + 3, y + 18, x + 9, y + 18, c);
        line(r, x + 3, y + 10, x + 3, y + 18, c);
        line(r, x + 9, y + 10, x + 16, y + 4, c);
        line(r, x + 9, y + 18, x + 16, y + 24, c);
        line(r, x + 16, y + 4, x + 16, y + 24, c);
        line(r, x + 23, y + 8, x + 27, y + 14, c);
        line(r, x + 27, y + 14, x + 23, y + 20, c);
    } else if (a == SL_OPEN_LANGUAGE || a == SL_OPEN_NETWORK_SETTINGS) {
        for (int i = 0; i < 32; ++i) {
            float u = i * 6.2831853f / 32, v = (i + 1) * 6.2831853f / 32;
            line(r, x + 14 + 12 * cosf(u), y + 14 + 12 * sinf(u), x + 14 + 12 * cosf(v),
                 y + 14 + 12 * sinf(v), c);
            line(r, x + 14 + 6 * cosf(u), y + 14 + 12 * sinf(u), x + 14 + 6 * cosf(v),
                 y + 14 + 12 * sinf(v), c);
        }
        line(r, x + 2, y + 14, x + 26, y + 14, c);
    } else if (a == SL_OPEN_QUALITY || a == SL_OPEN_RESOLUTION || a == SL_OPEN_MANUAL ||
               a == SL_OPEN_AV_SETTINGS || a == SL_OPEN_HOST_SETTINGS) {
        monitor(r, x + 1, y + 3, 28, c);
    } else {
        rounded(r, (sl_gfx_rect){x + 2, y + 2, 26, 26}, 13, c);
        line(r, x + 14, y + 7, x + 14, y + 9, bg);
        line(r, x + 14, y + 13, x + 14, y + 22, bg);
    }
}
sl_ui_renderer *sl_ui_renderer_create(sl_gfx *native) {
    if (TTF_Init())
        return NULL;
    sl_ui_renderer *r = calloc(1, sizeof(*r));
    if (!r) {
        TTF_Quit();
        return NULL;
    }
    r->renderer = native;
    r->backdrop = make_backdrop(r->renderer);
    r->outline = make_outline(r->renderer);
    r->text_alpha = 1.f;
    r->base_ui = calloc(1, sizeof(*r->base_ui));
    r->overlay = sl_gfx_create_texture(r->renderer, SL_GFX_RGBA8, SL_GFX_TARGET, 1280, 720);
    if (r->overlay)
        sl_gfx_texture_blend(r->overlay, SL_GFX_BLEND_ALPHA);
    for (int f = 0; f < 3; ++f) {
        size_t bytes;
        const char *path;
        const void *data = sl_system_font(f, &bytes, &path);
        for (int s = 0; s < 9; ++s) {
            if (data && bytes)
                r->fonts[f][s] = TTF_OpenFontRW(SDL_RWFromConstMem(data, (int)bytes), 1, sizes[s]);
            else if (path)
                r->fonts[f][s] = TTF_OpenFont(path, sizes[s]);
        }
    }
    if (!r->base_ui || !r->fonts[0][0] || !r->fonts[1][0]) {
        sl_ui_renderer_destroy(r);
        return NULL;
    }
    sl_gfx_draw_blend(r->renderer, SL_GFX_BLEND_ALPHA);
    return r;
}
/* Precompute a small separable blur once per downloaded image. No readback,
 * allocation or filtering is needed during the launch animation. */
static sl_gfx_texture *blurred_cover(sl_ui_renderer *r, const sl_artwork_image *image) {
    int w = 192, h = (int)(192.f * image->height / image->width);
    if (h < 1)
        h = 1;
    if (h > 192)
        h = 192;
    unsigned char *pixels = malloc((size_t)w * h * 8);
    if (!pixels)
        return NULL;
    unsigned char *temp = pixels + w * h * 4;
    for (int y = 0; y < h; ++y)
        for (int x = 0; x < w; ++x)
            memcpy(pixels + (y * w + x) * 4,
                   image->pixels +
                       ((y * image->height / h) * image->width + x * image->width / w) * 4,
                   4);
    for (int pass = 0; pass < 2; ++pass) {
        for (int y = 0; y < h; ++y)
            for (int x = 0; x < w; ++x)
                for (int c = 0; c < 4; ++c) {
                    unsigned sum = 0;
                    for (int k = -1; k <= 1; ++k) {
                        int sx = x, sy = y;
                        if (pass % 2)
                            sy = y + k;
                        else
                            sx = x + k;
                        if (sx < 0)
                            sx = 0;
                        if (sx >= w)
                            sx = w - 1;
                        if (sy < 0)
                            sy = 0;
                        if (sy >= h)
                            sy = h - 1;
                        sum += pixels[(sy * w + sx) * 4 + c];
                    }
                    temp[(y * w + x) * 4 + c] = sum / 3;
                }
        memcpy(pixels, temp, (size_t)w * h * 4);
    }
    sl_gfx_texture *texture = sl_gfx_create_texture(r->renderer, SL_GFX_RGBA8, SL_GFX_STATIC, w, h);
    if (texture) {
        sl_gfx_upload(texture, NULL, pixels, w * 4);
        sl_gfx_texture_blend(texture, SL_GFX_BLEND_ALPHA);
        sl_gfx_texture_linear(texture, 1);
    }
    free(pixels);
    return texture;
}
static bool launch_background(sl_ui_renderer *r, const sl_ui_model *m) {
    bool handoff = m->page == SL_STREAM && m->now >= m->stream_started_at &&
                   m->now - m->stream_started_at < 180;
    if ((!handoff && m->page != SL_CONNECTING) || !m->intent.game_id)
        return false;
    int index = -1;
    for (int i = 0; i < 8; ++i)
        if (r->covers[i].id == m->intent.game_id && r->covers[i].texture)
            index = i;
    if (index < 0)
        return false;
    r->covers[index].used = ++r->tick;
    float t = fminf(1.f, (m->now >= m->launch_at ? m->now - m->launch_at : 0) / 420.f);
    /* Strong initial acceleration and a short settle, without spring overshoot. */
    float p = handoff ? 1.f : 1.f - powf(1.f - t, 4.f);
    float alpha = handoff ? 1.f - (m->now - m->stream_started_at) / 180.f : 1.f;
    int iw = r->covers[index].w, ih = r->covers[index].h;
    const sl_control *c = &m->launch_card;
    float start_scale = c->w ? fminf((c->w - 16.f) / iw, 198.f / ih) : 0.f;
    float end_scale = fmaxf(1280.f / iw, 720.f / ih);
    float scale = start_scale + (end_scale - start_scale) * p;
    float cx = c->w ? c->x + c->w / 2.f : 640.f;
    float cy = c->w ? c->y + 8.f + 99.f : 360.f;
    cx += (640.f - cx) * p;
    cy += (360.f - cy) * p;
    sl_gfx_frect dest = {cx - iw * scale / 2, cy - ih * scale / 2, iw * scale, ih * scale};
    {
        sl_gfx_texture_alpha(r->covers[index].texture, (Uint8)(255 * alpha));
        sl_gfx_copy_f(r->renderer, r->covers[index].texture, NULL, &dest);
    }
    if (r->covers[index].blurred) {
        sl_gfx_texture_alpha(r->covers[index].blurred, (Uint8)(90 * p * alpha));
        sl_gfx_copy_f(r->renderer, r->covers[index].blurred, NULL, &dest);
    }
    rect(r->renderer, (sl_gfx_rect){0, 0, 1280, 720},
         (sl_gfx_color){9, 12, 20, (Uint8)(120 * p * alpha)});
    return true;
}
static void draw_cover(sl_ui_renderer *r, uint64_t id, sl_gfx_rect box, uint64_t now,
                       bool unavailable) {
    if (!r->artwork || !sl_artwork_appid(id))
        return;
    int index = -1;
    for (int i = 0; i < 8; ++i)
        if (r->covers[i].id == id) {
            index = i;
            break;
        }
    if (index < 0) {
        sl_artwork_request(r->artwork, id);
        sl_artwork_image image;
        if (!sl_artwork_take(r->artwork, id, &image))
            return;
        index = 0;
        for (int i = 1; i < 8; ++i)
            if (r->covers[i].used < r->covers[index].used)
                index = i;
        sl_gfx_destroy_texture(r->covers[index].texture);
        sl_gfx_destroy_texture(r->covers[index].blurred);
        sl_gfx_destroy_texture(r->covers[index].grayscale);
        r->covers[index].blurred = blurred_cover(r, &image);
        r->covers[index].texture = sl_gfx_create_texture(r->renderer, SL_GFX_RGBA8, SL_GFX_STATIC,
                                                         image.width, image.height);
        if (r->covers[index].texture) {
            sl_gfx_upload(r->covers[index].texture, NULL, image.pixels, image.width * 4);
            sl_gfx_texture_blend(r->covers[index].texture, SL_GFX_BLEND_ALPHA);
        }
        /* Reuse the decoded pixels once; no filtering or allocation on status changes. */
        for (size_t i = 0; i < (size_t)image.width * image.height; ++i) {
            unsigned char *pixel = image.pixels + i * 4;
            unsigned char gray = (77U * pixel[0] + 150U * pixel[1] + 29U * pixel[2]) >> 8;
            pixel[0] = pixel[1] = pixel[2] = gray;
        }
        r->covers[index].grayscale = sl_gfx_create_texture(r->renderer, SL_GFX_RGBA8, SL_GFX_STATIC,
                                                           image.width, image.height);
        if (r->covers[index].grayscale) {
            if (sl_gfx_upload(r->covers[index].grayscale, NULL, image.pixels, image.width * 4)) {
                sl_gfx_destroy_texture(r->covers[index].grayscale);
                r->covers[index].grayscale = NULL;
            } else
                sl_gfx_texture_blend(r->covers[index].grayscale, SL_GFX_BLEND_ALPHA);
        }
        r->covers[index].w = image.width;
        r->covers[index].h = image.height;
        free(image.pixels);
        r->covers[index].id = id;
        r->covers[index].ready_at = now;
    }
    r->covers[index].used = ++r->tick;
    sl_gfx_texture *texture = unavailable ? r->covers[index].grayscale : r->covers[index].texture;
    if (!texture)
        return;
    /* Contain the complete header artwork; never crop the game's logo. */
    float scale = fminf((float)box.w / r->covers[index].w, (float)box.h / r->covers[index].h);
    int w = (int)(r->covers[index].w * scale), h = (int)(r->covers[index].h * scale);
    sl_gfx_rect target = {box.x + (box.w - w) / 2, box.y + (box.h - h) / 2, w, h};
    Uint8 alpha = (Uint8)(255.f * fminf(1.f, (float)(now - r->covers[index].ready_at) / 180.f));
    sl_gfx_texture_alpha(texture, alpha);
    sl_gfx_copy(r->renderer, texture, NULL, &target);
}
/* ---- Caldera: portada estilo Big Picture --------------------------------- */
static const sl_gfx_color cal_bg = {12, 18, 28, 255}, cal_blue = {26, 159, 255, 255},
                          cal_blue_soft = {130, 196, 255, 255}, cal_fg = {238, 243, 248, 255},
                          cal_muted = {178, 192, 208, 255}, cal_ink = {6, 18, 34, 255};

static float cal_ease(float t) {
    t = fmaxf(0.f, fminf(1.f, t));
    return 1.f - powf(1.f - t, 3.f);
}

/* Sombra/brillo: textura difusa estirada. Un quad, en vez de cientos de líneas. */
#define CAL_SOFT 64
#define CAL_SOFT_EDGE 20
static void caldera_soft(sl_ui_renderer *r, sl_gfx_rect box, int spread, sl_gfx_color c) {
    if (!r->cal_soft) {
        unsigned char *px = malloc(CAL_SOFT * CAL_SOFT * 4);
        if (!px)
            return;
        for (int y = 0; y < CAL_SOFT; ++y)
            for (int x = 0; x < CAL_SOFT; ++x) {
                float dx = fmaxf(0.f, fabsf(x + .5f - CAL_SOFT / 2.f) - (CAL_SOFT / 2.f - CAL_SOFT_EDGE));
                float dy = fmaxf(0.f, fabsf(y + .5f - CAL_SOFT / 2.f) - (CAL_SOFT / 2.f - CAL_SOFT_EDGE));
                float d = sqrtf(dx * dx + dy * dy) / CAL_SOFT_EDGE;
                float a = d >= 1.f ? 0.f : (1.f - d) * (1.f - d);
                unsigned char *p = px + (y * CAL_SOFT + x) * 4;
                p[0] = p[1] = p[2] = 255;
                p[3] = (unsigned char)(255.f * a);
            }
        r->cal_soft = sl_gfx_create_texture(r->renderer, SL_GFX_RGBA8, SL_GFX_STATIC, CAL_SOFT, CAL_SOFT);
        if (r->cal_soft) {
            sl_gfx_upload(r->cal_soft, NULL, px, CAL_SOFT * 4);
            sl_gfx_texture_blend(r->cal_soft, SL_GFX_BLEND_ALPHA);
            sl_gfx_texture_linear(r->cal_soft, 1);
        }
        free(px);
        if (!r->cal_soft)
            return;
    }
    sl_gfx_texture_color(r->cal_soft, c.r, c.g, c.b);
    sl_gfx_texture_alpha(r->cal_soft, c.a);
    sl_gfx_rect dst = {box.x - spread, box.y - spread, box.w + 2 * spread, box.h + 2 * spread};
    sl_gfx_copy(r->renderer, r->cal_soft, NULL, &dst);
}

/* Esquinas redondeadas horneadas en el alfa de la portada (el fondo cambia, no hay máscara). */
static void caldera_round(sl_artwork_image *im, int radius) {
    for (int y = 0; y < radius; ++y)
        for (int x = 0; x < radius; ++x) {
            float dx = radius - x - .5f, dy = radius - y - .5f;
            float d = sqrtf(dx * dx + dy * dy) - radius;
            float a = fmaxf(0.f, fminf(1.f, .5f - d));
            if (a >= 1.f)
                continue;
            int xs[2] = {x, im->width - 1 - x}, ys[2] = {y, im->height - 1 - y};
            for (int i = 0; i < 2; ++i)
                for (int j = 0; j < 2; ++j) {
                    unsigned char *p = im->pixels + ((size_t)ys[j] * im->width + xs[i]) * 4;
                    p[3] = (unsigned char)(p[3] * a);
                }
        }
}

static sl_gfx_texture *caldera_art(sl_ui_renderer *r, uint32_t appid, sl_caldera_art kind,
                                   uint64_t now, uint64_t *ready_at) {
    if (!r->caldera || !appid)
        return NULL;
    int slot = -1, oldest = 0;
    for (int i = 0; i < CALDERA_ART; ++i) {
        if (r->cal_art[i].texture && r->cal_art[i].appid == appid && r->cal_art[i].kind == kind) {
            slot = i;
            break;
        }
        if (r->cal_art[i].used < r->cal_art[oldest].used)
            oldest = i;
    }
    if (slot < 0) {
        sl_caldera_request_art(r->caldera, appid, kind);
        sl_artwork_image image;
        if (!sl_caldera_take_art(r->caldera, appid, kind, &image))
            return NULL;
        if (kind == SL_CALDERA_COVER)
            caldera_round(&image, 18);
        slot = oldest;
        sl_gfx_destroy_texture(r->cal_art[slot].texture);
        r->cal_art[slot].texture = sl_gfx_create_texture(r->renderer, SL_GFX_RGBA8, SL_GFX_STATIC,
                                                         image.width, image.height);
        if (r->cal_art[slot].texture) {
            sl_gfx_upload(r->cal_art[slot].texture, NULL, image.pixels, image.width * 4);
            sl_gfx_texture_blend(r->cal_art[slot].texture, SL_GFX_BLEND_ALPHA);
            sl_gfx_texture_linear(r->cal_art[slot].texture, 1);
        }
        free(image.pixels);
        r->cal_art[slot].appid = appid;
        r->cal_art[slot].kind = kind;
        r->cal_art[slot].ready_at = now;
    }
    r->cal_art[slot].used = ++r->tick;
    if (ready_at)
        *ready_at = r->cal_art[slot].ready_at;
    return r->cal_art[slot].texture;
}

static void caldera_logo(sl_gfx *g, int x, int y) {
    /* Gota azul con brillo: el logo. */
    sl_gfx_draw_color(g, cal_blue.r, cal_blue.g, cal_blue.b, 255);
    for (int k = 0; k < 28; ++k) {
        float t = k / 27.f;
        float w = t < .55f ? 13.f * powf(t / .55f, 1.4f)
                           : 13.f * sqrtf(fmaxf(0.f, 1.f - powf((t - .55f) / .45f, 2.f)));
        int half = (int)(w + .5f);
        if (half > 0)
            sl_gfx_line(g, x + 14 - half, y + k, x + 14 + half, y + k);
    }
    sl_gfx_draw_color(g, 200, 232, 255, 255);
    for (int k = 14; k < 26; ++k) {
        float t = (k - 14) / 11.f;
        int half = (int)(5.f * sinf(3.14159f * fminf(1.f, t * 1.2f)) + .5f);
        if (half > 0)
            sl_gfx_line(g, x + 14 - half, y + k, x + 14 + half, y + k);
    }
}

static void caldera_hint(sl_ui_renderer *r, const char *key, const char *label, int x, int y,
                         bool focused) {
    if (focused)
        rounded(r->renderer, (sl_gfx_rect){x - 10, y - 5, text_width(r, label, 24) + 64, 44}, 22,
                (sl_gfx_color){255, 255, 255, 40});
    badge(r, key, x, y, (sl_gfx_color){232, 238, 244, 255});
    draw_text(r, label, x + 42, centered_y(r, label, 24, y, 34, 400), 400, 40, 24, cal_muted);
}

static void caldera_meta(const sl_caldera_game *g, char *out, size_t size) {
    char played[48] = "";
    if (g->minutes >= 60)
        snprintf(played, sizeof(played), " · %u h jugadas", g->minutes / 60);
    else if (g->minutes)
        snprintf(played, sizeof(played), " · %u min jugados", g->minutes);
    char last[48] = "";
    if (g->last_played) {
        time_t now = time(NULL);
        long days = now > (time_t)g->last_played ? (long)(now - g->last_played) / 86400 : 0;
        if (days == 0)
            snprintf(last, sizeof(last), " · Última vez: hoy");
        else if (days == 1)
            snprintf(last, sizeof(last), " · Última vez: ayer");
        else if (days < 60)
            snprintf(last, sizeof(last), " · Hace %ld días", days);
        else
            snprintf(last, sizeof(last), " · Hace %ld meses", days / 30);
    }
    snprintf(out, size, "%s%s%s", g->installed ? "Instalado" : "No instalado · se instala en la PC",
             played, last);
}

/* Fondo con fundido cruzado entre el juego anterior y el nuevo. */
static void caldera_backdrop(sl_ui_renderer *r, const sl_ui_model *m, const sl_caldera_game *sel,
                             float strength) {
    sl_gfx *g = r->renderer;
    sl_gfx_rect full = {0, 0, 1280, 720};
    uint32_t want = sel ? sel->appid : 0;
    if (want != r->cal_hero_now) {
        r->cal_hero_before = r->cal_hero_shown;
        r->cal_hero_now = want;
        r->cal_hero_at = m->now;
    }
    uint64_t ready = 0;
    sl_gfx_texture *hero = caldera_art(r, want, SL_CALDERA_HERO, m->now, &ready);
    sl_gfx_texture *before = r->cal_hero_before && r->cal_hero_before != want
                                 ? caldera_art(r, r->cal_hero_before, SL_CALDERA_HERO, m->now, NULL)
                                 : NULL;
    float a = 0.f;
    if (hero) {
        uint64_t from = ready > r->cal_hero_at ? ready : r->cal_hero_at;
        a = cal_ease((m->now - from) / 420.f);
        r->cal_hero_shown = want;
    }
    if (before && a < 1.f) {
        sl_gfx_texture_alpha(before, (Uint8)(255.f * strength));
        sl_gfx_copy(g, before, NULL, &full);
    }
    if (hero) {
        /* Leve acercamiento al entrar (Ken Burns corto). */
        float zoom = 1.f + .04f * (1.f - a);
        sl_gfx_frect box = {640.f - 640.f * zoom, 360.f - 360.f * zoom, 1280.f * zoom, 720.f * zoom};
        sl_gfx_texture_alpha(hero, (Uint8)(255.f * a * strength));
        sl_gfx_copy_f(g, hero, NULL, &box);
    }
}

static void caldera_card(sl_ui_renderer *r, const sl_ui_model *m, const sl_caldera_game *game,
                         sl_gfx_rect box, bool on, bool focused) {
    sl_gfx *g = r->renderer;
    if (on) {
        float pulse = cal_ease((m->now - m->caldera_sel_at) / 220.f);
        caldera_soft(r, (sl_gfx_rect){box.x, box.y + 6, box.w, box.h}, 26,
                     (sl_gfx_color){26, 159, 255, (Uint8)(150 * pulse)});
        rounded(g, (sl_gfx_rect){box.x - 4, box.y - 4, box.w + 8, box.h + 8}, 14,
                focused ? cal_blue : (sl_gfx_color){26, 159, 255, 150});
    } else
        caldera_soft(r, (sl_gfx_rect){box.x, box.y + 8, box.w, box.h}, 14,
                     (sl_gfx_color){0, 0, 0, 110});
    uint64_t ready = 0;
    sl_gfx_texture *cover = caldera_art(r, game->appid, SL_CALDERA_COVER, m->now, &ready);
    float a = cover ? cal_ease((m->now - ready) / 260.f) : 0.f;
    if (a < 1.f) {
        uint32_t hsh = game->appid * 2654435761u;
        rect(g, (sl_gfx_rect){box.x + 2, box.y + 2, box.w - 4, box.h - 4},
             (sl_gfx_color){(Uint8)(28 + (hsh >> 24) % 40), (Uint8)(38 + (hsh >> 16) % 40),
                            (Uint8)(56 + (hsh >> 8) % 60), 255});
        draw_text(r, game->name, box.x + 10, box.y + box.h - 82, box.w - 20, 74, 24, cal_fg);
    }
    if (cover) {
        sl_gfx_texture_alpha(cover, (Uint8)(255.f * a));
        sl_gfx_copy(g, cover, NULL, &box);
    }
    if (!game->installed) {
        int cx = box.x + box.w - 22, cy = box.y + 22;
        caldera_soft(r, (sl_gfx_rect){cx - 12, cy - 12, 24, 24}, 8, (sl_gfx_color){0, 0, 0, 230});
        sl_gfx_draw_color(g, 255, 255, 255, 255);
        for (int k = -1; k <= 1; ++k) {
            sl_gfx_line(g, cx + k, cy - 8, cx + k, cy + 4);
            sl_gfx_line(g, cx - 6, cy - 1 + k, cx, cy + 5 + k);
            sl_gfx_line(g, cx + 6, cy - 1 + k, cx, cy + 5 + k);
        }
        sl_gfx_line(g, cx - 7, cy + 9, cx + 7, cy + 9);
        sl_gfx_line(g, cx - 7, cy + 10, cx + 7, cy + 10);
    }
}

/* Pantalla de "Conectando" con estilo Caldera: arte del juego, portada y barra azul. */
static void draw_caldera_connecting(sl_ui_renderer *r, const sl_ui_model *m) {
    sl_gfx *g = r->renderer;
    uint32_t appid = m->intent.game_id <= UINT32_MAX ? (uint32_t)m->intent.game_id : 0;
    const sl_caldera_game *game = NULL;
    for (int i = 0; m->caldera && appid && i < m->caldera->count; ++i)
        if (m->caldera->games[i].appid == appid)
            game = &m->caldera->games[i];
    float in = cal_ease((m->now - m->entered_at) / 380.f);
    rect(g, (sl_gfx_rect){0, 0, 1280, 720}, cal_bg);
    uint64_t ready = 0;
    sl_gfx_texture *hero = caldera_art(r, appid, SL_CALDERA_HERO, m->now, &ready);
    if (hero) {
        float zoom = 1.06f - .06f * in;
        sl_gfx_frect box = {640.f - 640.f * zoom, 360.f - 360.f * zoom, 1280.f * zoom, 720.f * zoom};
        sl_gfx_texture_alpha(hero, (Uint8)(150.f * in));
        sl_gfx_copy_f(g, hero, NULL, &box);
    }
    /* Velo: más oscuro abajo y a la izquierda, donde va el texto. */
    rect(g, (sl_gfx_rect){0, 0, 1280, 720}, (sl_gfx_color){12, 18, 28, 120});
    for (int k = 0; k < 12; ++k)
        rect(g, (sl_gfx_rect){0, 360 + k * 30, 1280, 30},
             (sl_gfx_color){12, 18, 28, (Uint8)(14 * k)});
    caldera_logo(g, 56, 40);
    draw_text(r, "Caldera", 96, centered_y(r, "Caldera", 28, 38, 32, 200), 200, 40, 28, cal_fg);

    int lift = (int)(24.f * (1.f - in));
    int text_x = 120;
    sl_gfx_texture *cover = caldera_art(r, appid, SL_CALDERA_COVER, m->now, NULL);
    if (cover) {
        sl_gfx_rect box = {120, 180 + lift, 220, 330};
        caldera_soft(r, (sl_gfx_rect){box.x, box.y + 10, box.w, box.h}, 34,
                     (sl_gfx_color){26, 159, 255, (Uint8)(110 * in)});
        sl_gfx_texture_alpha(cover, (Uint8)(255.f * in));
        sl_gfx_copy(g, cover, NULL, &box);
        text_x = 400;
    }
    float alpha = r->text_alpha;
    r->text_alpha = in;
    const char *title = game ? game->name : appid ? "Juego" : "Big Picture";
    const char *host = m->intent.host.name[0] ? m->intent.host.name : m->intent.text;
    char where[128];
    snprintf(where, sizeof(where), "en %s", host[0] ? host : "tu PC");
    draw_text(r, m->page == SL_STOPPING ? (m->ending_game ? "CERRANDO" : "DESCONECTANDO") : "ABRIENDO",
              text_x, 262 + lift, 700, 30, 22, cal_blue_soft);
    draw_text(r, title, text_x, 294 + lift, 1200 - text_x, 120, 48, cal_fg);
    draw_text(r, where, text_x, 366 + lift, 700, 36, 26, cal_muted);
    /* Barra indeterminada azul. */
    int bar_w = 360, bar_y = 430 + lift;
    rounded(g, (sl_gfx_rect){text_x, bar_y, bar_w, 4}, 2, (sl_gfx_color){40, 56, 80, 255});
    float phase = ((m->now - m->entered_at) % 1400) / 1400.f;
    float t = cal_ease(phase < .5f ? phase * 2 : 2 - phase * 2);
    rounded(g, (sl_gfx_rect){text_x + (int)((bar_w - 90) * t), bar_y, 90, 4}, 2, cal_blue);
    r->text_alpha = alpha;
    if (m->page == SL_CONNECTING)
        caldera_hint(r, "B", "Cancelar", 64, 660, false);
    else if (m->ending_game)
        caldera_hint(r, "B", "Dejar de esperar", 64, 660, false);
}

/* Corta el texto en palabras para que no parta una a la mitad. */
static void word_wrap(sl_ui_renderer *r, const char *in, int size, int width, char *out, size_t cap) {
    size_t n = 0, last_space = 0;
    int line_w = 0;
    const char *s = in;
    while (*s && n + 5 < cap) {
        const char *start = s;
        uint32_t cp = utf8(&s);
        size_t len = (size_t)(s - start);
        glyph *g = get_glyph(r, cp, size);
        int adv = g ? g->advance : 0;
        if (cp == ' ')
            last_space = n;
        if (line_w + adv > width && last_space) {
            out[last_space] = '\n';
            out[n] = 0;
            line_w = text_width(r, out + last_space + 1, size);
            last_space = 0;
        }
        memcpy(out + n, start, len);
        n += len;
        out[n] = 0;
        line_w += adv;
    }
    out[n] = 0;
}

/* Flechita llena hacia la izquierda (dir -1) o la derecha (dir 1), centrada en (x, y). */
static void arrow(sl_gfx *g, int x, int y, int dir, sl_gfx_color c) {
    sl_gfx_draw_color(g, c.r, c.g, c.b, c.a);
    for (int k = -7; k <= 7; ++k) {
        int len = 8 - (k < 0 ? -k : k);
        if (dir > 0)
            sl_gfx_line(g, x - 4, y + k, x - 4 + len, y + k);
        else
            sl_gfx_line(g, x + 4 - len, y + k, x + 4, y + k);
    }
}

/* Hoja de Ajustes de Caldera: entra desde la derecha. */
static void draw_caldera_cfg(sl_ui_renderer *r, const sl_ui_model *m) {
    float t = cal_ease((m->now - m->caldera_cfg_at) / 260.f);
    float k = m->caldera_cfg ? t : 1.f - t;
    if (k <= 0.f)
        return;
    sl_gfx *g = r->renderer;
    rect(g, (sl_gfx_rect){0, 0, 1280, 720}, (sl_gfx_color){4, 8, 14, (Uint8)(150 * k)});
    int w = 620, x = 1280 - (int)(w * k);
    caldera_soft(r, (sl_gfx_rect){x, 0, w + 40, 720}, 40, (sl_gfx_color){0, 0, 0, (Uint8)(170 * k)});
    rect(g, (sl_gfx_rect){x, 0, w, 720}, (sl_gfx_color){13, 20, 31, 252});
    rect(g, (sl_gfx_rect){x, 0, 1, 720}, (sl_gfx_color){255, 255, 255, 18});
    float alpha = r->text_alpha;
    r->text_alpha = k;
    int px = x + 44;
    draw_text(r, "Ajustes", px, 34, 400, 50, 40, cal_fg);
    /* Estado de la PC. */
    bool online = sl_ui_caldera_online(m);
    const sl_host *h = m->store.registry.selected >= 0 && m->store.registry.selected < m->store.registry.count
                           ? &m->store.registry.hosts[m->store.registry.selected]
                           : NULL;
    char pc[120];
    snprintf(pc, sizeof(pc), "%s · %s", h && h->name[0] ? h->name : "PC",
             !online ? "dormida o sin conexión" : m->caldera_cfg_pc.valid ? "conectada" : "sin el ayudante");
    rounded(g, (sl_gfx_rect){px, 98, 10, 10}, 5, online && m->caldera_cfg_pc.valid ? (sl_gfx_color){95, 211, 141, 255} : cal_muted);
    draw_text(r, pc, px + 20, 88, w - 100, 30, 22, cal_muted);

    int rows[16];
    int n = sl_ui_caldera_cfg_rows(m, rows, 16);
    int sel = m->caldera_cfg_sel < n ? m->caldera_cfg_sel : n - 1;
    const int top = 136, row_h = 60, visible = 7;
    float target = sel < visible - 2 ? 0.f : (float)(sel - (visible - 2));
    if (target > n - visible)
        target = n > visible ? (float)(n - visible) : 0.f;
    r->cal_cfg_scroll += (target - r->cal_cfg_scroll) * 0.25f;
    sl_gfx_rect clip = {x, top - 6, w, visible * row_h + 6};
    sl_gfx_clip(g, &clip);
    const char *detail_sel = "";
    for (int i = 0; i < n; ++i) {
        int y = top + (int)((i - r->cal_cfg_scroll) * row_h);
        if (y + row_h < top - 6 || y > top + visible * row_h)
            continue;
        const char *label, *detail;
        char value[64];
        int kind;
        bool enabled, on;
        sl_ui_caldera_cfg_row(m, rows[i], &label, value, sizeof(value), &detail, &kind, &enabled, &on);
        bool focused = i == sel;
        if (focused) {
            detail_sel = detail;
            rounded(g, (sl_gfx_rect){x + 24, y, w - 48, row_h - 6}, 14, (sl_gfx_color){26, 159, 255, 46});
            rect(g, (sl_gfx_rect){x + 24, y + 12, 4, row_h - 30}, cal_blue);
        }
        if (rows[i] == SL_CFG_FINOS || rows[i] == SL_CFG_NSL)
            rect(g, (sl_gfx_rect){x + 44, y - 4, w - 88, 1}, (sl_gfx_color){255, 255, 255, 16});
        sl_gfx_color ink = !enabled ? (sl_gfx_color){110, 122, 140, 255} : focused ? cal_fg : (sl_gfx_color){214, 222, 232, 255};
        draw_text(r, label, px, centered_y(r, label, 26, y, row_h - 6, w - 300), w - 300, row_h, 26, ink);
        int right = x + w - 48;
        if (kind == 1) {
            sl_gfx_color track = on && enabled ? cal_blue : (sl_gfx_color){40, 54, 76, 255};
            rounded(g, (sl_gfx_rect){right - 52, y + (row_h - 6 - 28) / 2, 52, 28}, 14, track);
            rounded(g, (sl_gfx_rect){right - (on ? 26 : 50), y + (row_h - 6 - 24) / 2, 24, 24}, 12,
                    enabled ? (sl_gfx_color){255, 255, 255, 255} : (sl_gfx_color){150, 160, 175, 255});
        } else if (kind == 2) {
            arrow(g, right - 6, y + (row_h - 6) / 2, 1, focused ? cal_blue_soft : cal_muted);
        } else {
            const char *shown = enabled ? value : "—";
            int vw = text_width(r, shown, 24);
            sl_gfx_color vc = !enabled ? (sl_gfx_color){110, 122, 140, 255} : focused ? cal_blue_soft : cal_muted;
            draw_text(r, shown, right - vw - (focused ? 24 : 0), centered_y(r, shown, 24, y, row_h - 6, vw + 2),
                      vw + 2, row_h, 24, vc);
            if (focused && enabled) {
                arrow(g, right - vw - 40, y + (row_h - 6) / 2, -1, cal_blue_soft);
                arrow(g, right - 6, y + (row_h - 6) / 2, 1, cal_blue_soft);
            }
        }
    }
    sl_gfx_clip(g, NULL);
    if (r->cal_cfg_scroll > 0.05f)
        rect(g, (sl_gfx_rect){x + 44, top - 7, w - 88, 1}, (sl_gfx_color){255, 255, 255, 20});
    /* Explicación de la fila elegida. */
    char wrapped[400];
    word_wrap(r, detail_sel, 22, w - 92, wrapped, sizeof(wrapped));
    draw_text(r, wrapped, px, 572, w - 88, 70, 22, cal_muted);
    /* Ayudas. */
    rect(g, (sl_gfx_rect){x, 668, w, 1}, (sl_gfx_color){255, 255, 255, 22});
    caldera_hint(r, "B", "Volver", x + w - 170, 677, false);
    caldera_hint(r, "A", "Elegir", x + w - 330, 677, false);
    arrow(g, px + 6, 694, -1, (sl_gfx_color){232, 238, 244, (Uint8)(255 * k)});
    arrow(g, px + 24, 694, 1, (sl_gfx_color){232, 238, 244, (Uint8)(255 * k)});
    draw_text(r, "Cambiar", px + 42, centered_y(r, "Cambiar", 24, 677, 34, 200), 200, 40, 24, cal_muted);
    r->text_alpha = alpha;
}
/* Aviso breve arriba de todo (p. ej. suspender). */
static void draw_caldera_notice(sl_ui_renderer *r, const sl_ui_model *m) {
    if (!m->caldera_notice[0] || m->now - m->caldera_notice_at >= 3000)
        return;
    int w = text_width(r, m->caldera_notice, 26) + 56;
    rounded(r->renderer, (sl_gfx_rect){(1280 - w) / 2, 86, w, 56}, 18, (sl_gfx_color){17, 24, 35, 235});
    draw_text(r, m->caldera_notice, (1280 - w) / 2 + 28,
              centered_y(r, m->caldera_notice, 26, 86, 56, w), w, 60, 26, cal_fg);
}
/* Elegir PC: hoja desde la derecha, debajo del nombre de la PC. */
static void draw_caldera_pcs(sl_ui_renderer *r, const sl_ui_model *m) {
    float t = cal_ease((m->now - m->caldera_pcs_at) / 260.f);
    float k = m->caldera_pcs ? t : 1.f - t;
    if (!m->caldera_pcs_at || k <= 0.f)
        return;
    sl_gfx *g = r->renderer;
    const sl_host_registry *hosts = &m->store.registry;
    int w = SL_CALDERA_PCS_W, x = 1280 - (int)(w * k), px = x + 44;
    rect(g, (sl_gfx_rect){0, 0, 1280, 720}, (sl_gfx_color){4, 8, 14, (Uint8)(150 * k)});
    caldera_soft(r, (sl_gfx_rect){x, 0, w + 40, 720}, 40, (sl_gfx_color){0, 0, 0, (Uint8)(170 * k)});
    rect(g, (sl_gfx_rect){x, 0, w, 720}, (sl_gfx_color){13, 20, 31, 252});
    rect(g, (sl_gfx_rect){x, 0, 1, 720}, (sl_gfx_color){255, 255, 255, 18});
    float alpha = r->text_alpha;
    r->text_alpha = k;
    draw_text(r, "Conectarse a", px, 34, 460, 50, 40, cal_fg);
    draw_text(r, "Las PCs de tu red aparecen solas.", px, 88, w - 88, 34, 22, cal_muted);
    int first = sl_ui_caldera_pcs_first(m), total = hosts->count + 1;
    for (int i = first; i < total && i < first + SL_CALDERA_PCS_SHOWN; ++i) {
        int y = SL_CALDERA_PCS_TOP + (i - first) * SL_CALDERA_PCS_ROW, h = SL_CALDERA_PCS_ROW - 6;
        if (i == m->caldera_pcs_sel) {
            rounded(g, (sl_gfx_rect){x + 24, y, w - 48, h}, 14, (sl_gfx_color){26, 159, 255, 46});
            rect(g, (sl_gfx_rect){x + 24, y + 14, 4, h - 28}, cal_blue);
        }
        if (i == hosts->count) {
            draw_text(r, "+", px + 2, centered_y(r, "+", 30, y, h, 40), 40, h, 30, cal_blue_soft);
            draw_text(r, "Agregar otra PC", px + 34, centered_y(r, "Agregar otra PC", 26, y, h, 400),
                      400, h, 26, cal_blue_soft);
            continue;
        }
        const sl_host *host = &hosts->hosts[i];
        bool online = sl_host_online(host, m->now);
        bool here = !sl_ui_adding_host(m) && i == hosts->selected;
        char state[120];
        snprintf(state, sizeof(state), "%s%s%s", host->system, host->system[0] ? " · " : "",
                 !host->paired ? (online ? "tocá A para vincularla" : "sin vincular, no responde")
                 : !online     ? "apagada o dormida"
                 : here        ? "conectada"
                               : "encendida, lista");
        rounded(g, (sl_gfx_rect){px, y + 19, 10, 10}, 5,
                !online        ? (sl_gfx_color){120, 128, 140, 255}
                : host->paired ? (sl_gfx_color){74, 222, 128, 255}
                               : (sl_gfx_color){245, 190, 80, 255});
        const char *name = host->name[0] ? host->name : host->address;
        draw_text(r, name, px + 24, y + 6, w - 160, 34, 26, online || here ? cal_fg : cal_muted);
        draw_text(r, state, px + 24, y + 38, w - 130, 28, 20, cal_muted);
    }
    rect(g, (sl_gfx_rect){x, 668, w, 1}, (sl_gfx_color){255, 255, 255, 22});
    caldera_hint(r, "B", "Volver", x + w - 170, 677, false);
    caldera_hint(r, "A", "Conectar", x + w - 340, 677, false);
    r->text_alpha = alpha;
}
static void draw_caldera(sl_ui_renderer *r, const sl_ui_model *m) {
    sl_gfx *g = r->renderer;
    const sl_layout *l = &m->layout;
    const sl_caldera_game *sel = sl_ui_caldera_selected(m);
    bool grid = m->caldera_tab == 1;
    rect(g, (sl_gfx_rect){0, 0, 1280, 720}, cal_bg);
    caldera_backdrop(r, m, sel, grid ? .45f : 1.f);

    /* Degradados: en la fila, izquierda + abajo; en la cuadrícula, velo parejo. */
    if (grid)
        rect(g, (sl_gfx_rect){0, 0, 1280, 720}, (sl_gfx_color){12, 18, 28, 200});
    else {
        for (int x = 0; x < 1280; x += 20) {
            float t = x / 1280.f;
            float a = t < .5f ? 240.f - 70.f * (t / .5f) : 170.f - 130.f * ((t - .5f) / .5f);
            rect(g, (sl_gfx_rect){x, 0, 20, 720}, (sl_gfx_color){12, 18, 28, (Uint8)a});
        }
        for (int y = 330; y < 720; y += 6) {
            float t = (y - 330) / 390.f;
            rect(g, (sl_gfx_rect){0, y, 1280, 6},
                 (sl_gfx_color){12, 18, 28, (Uint8)(255.f * fminf(1.f, t * 1.6f))});
        }
    }

    /* Portadas (antes que la barra, para que la cuadrícula pase por debajo). */
    int view[SL_CALDERA_MAX];
    int n = sl_ui_caldera_view(m, view, SL_CALDERA_MAX);
    for (int k = m->caldera_sel - 3; k <= m->caldera_sel + (grid ? 21 : 9); ++k)
        if (k >= 0 && k < n)
            caldera_art(r, m->caldera->games[view[k]].appid, SL_CALDERA_COVER, m->now, NULL);
    const sl_control *chosen = NULL;
    for (int i = 0; i < l->count; ++i) {
        const sl_control *c = &l->controls[i];
        if (c->action != SL_CALDERA_GAME || c->arg < 0 || c->arg >= n)
            continue;
        if (c->arg == m->caldera_sel) {
            chosen = c; /* La elegida va encima de todas. */
            continue;
        }
        caldera_card(r, m, &m->caldera->games[view[c->arg]], (sl_gfx_rect){c->x, c->y, c->w, c->h},
                     false, false);
    }
    if (chosen) {
        sl_gfx_rect box = {chosen->x, chosen->y, chosen->w, chosen->h};
        if (grid) {
            /* Pop suave al elegir. */
            float s = 1.f + .07f * cal_ease((m->now - m->caldera_sel_at) / 200.f);
            int w = (int)(box.w * s), h = (int)(box.h * s);
            box = (sl_gfx_rect){box.x - (w - box.w) / 2, box.y - (h - box.h) / 2, w, h};
        }
        caldera_card(r, m, &m->caldera->games[view[chosen->arg]], box, true,
                     m->focus == chosen->id);
    }

    /* Barra superior. */
    if (grid)
        rect(g, (sl_gfx_rect){0, 0, 1280, 138}, (sl_gfx_color){12, 18, 28, 235});
    caldera_logo(g, 48, 22);
    draw_text(r, "Caldera", 84, centered_y(r, "Caldera", 30, 16, 44, 200), 200, 44, 30, cal_fg);
    for (int i = 0; i < l->count; ++i) {
        const sl_control *c = &l->controls[i];
        if (c->action != SL_CALDERA_TAB)
            continue;
        bool on = c->arg == m->caldera_tab;
        if (on)
            rounded(g, (sl_gfx_rect){c->x, c->y, c->w, c->h}, c->h / 2, cal_fg);
        if (m->focus == c->id)
            rounded(g, (sl_gfx_rect){c->x - 3, c->y - 3, c->w + 6, c->h + 6}, c->h / 2 + 3,
                    (sl_gfx_color){26, 159, 255, 120});
        int tw = text_width(r, c->label, 24);
        draw_text(r, c->label, c->x + (c->w - tw) / 2,
                  centered_y(r, c->label, 24, c->y, c->h, c->w), c->w, c->h, 24,
                  on ? cal_bg : cal_muted);
    }
    {
        const sl_host_registry *hr = &m->store.registry;
        const sl_host *h =
            hr->selected >= 0 && hr->selected < hr->count ? &hr->hosts[hr->selected] : NULL;
        char clock[8] = "";
        time_t now = time(NULL);
        struct tm local;
        if (localtime_r(&now, &local))
            strftime(clock, sizeof(clock), "%H:%M", &local);
        int cw = text_width(r, clock, 24);
        draw_text(r, clock, 1232 - cw, centered_y(r, clock, 24, 16, 44, 100), 100, 44, 24,
                  cal_muted);
        char name[96];
        snprintf(name, sizeof(name), "%s%s", h && h->name[0] ? h->name : "PC",
                 h && !sl_host_online(h, m->now) ? (m->caldera_waking ? " · despertando" : " · dormida")
                 : sl_ui_caldera_preparing(m) ? " · abriendo Steam" : "");
        int nw = text_width(r, name, 24);
        if (nw > 290)
            nw = 290;
        int nx = 1232 - cw - 40 - nw;
        bool online = h && sl_host_online(h, m->now);
        /* Botón para cambiar de PC: − y el nombre. */
        rounded(g, (sl_gfx_rect){nx - 78, 16, nw + 96, 44}, 22, (sl_gfx_color){255, 255, 255, 26});
        badge(r, "−", nx - 73, 21, (sl_gfx_color){232, 238, 244, 255});
        rounded(g, (sl_gfx_rect){nx - 20, 33, 10, 10}, 5,
                online ? (sl_gfx_color){74, 222, 128, 255} : (sl_gfx_color){120, 128, 140, 255});
        draw_text(r, name, nx, centered_y(r, name, 24, 16, 44, nw + 4), nw + 4, 44, 24, cal_muted);
    }

    /* Juego elegido: el texto entra deslizándose. */
    float in = cal_ease((m->now - m->caldera_sel_at) / 300.f);
    int slide = (int)(26.f * (1.f - in));
    char meta[160] = "";
    if (sel)
        caldera_meta(sel, meta, sizeof(meta));
    if (sel && grid) {
        char line[200];
        snprintf(line, sizeof(line), "Todos tus juegos · %d", n);
        draw_text(r, line, 84, 82, 400, 40, 24, cal_blue_soft);
        r->text_alpha = in;
        int nw = text_width(r, sel->name, 26);
        if (nw > 520)
            nw = 520;
        draw_text(r, sel->name, 1196 - nw - slide, 82, nw + 2, 40, 26, cal_fg);
        r->text_alpha = 1.f;
    } else if (sel) {
        const char *tag = !sel->installed ? "En tu biblioteca"
                          : m->caldera_sel == 0 && sel->last_played ? "Seguir jugando"
                                                                    : "Instalado";
        r->text_alpha = in;
        draw_text(r, tag, 64 + slide, 96, 700, 40, 24, cal_blue_soft);
        int size = text_width(r, sel->name, 72) <= 800 ? 72 : 44;
        draw_text(r, sel->name, 64 + slide, size == 72 ? 120 : 132, 820, size == 72 ? 90 : 110,
                  size, cal_fg);
        draw_text(r, meta, 64 + slide, 238, 900, 40, 24, (sl_gfx_color){196, 206, 216, 255});
        r->text_alpha = 1.f;
        char title[64];
        snprintf(title, sizeof(title), "Instalados · %d", n);
        draw_text(r, title, 64, 362, 600, 40, 24, (sl_gfx_color){219, 227, 234, 255});
    }
    for (int i = 0; i < l->count; ++i) {
        const sl_control *c = &l->controls[i];
        if (c->action != SL_CALDERA_PLAY)
            continue;
        if (m->focus == c->id)
            rounded(g, (sl_gfx_rect){c->x - 4, c->y - 4, c->w + 8, c->h + 8}, 14,
                    (sl_gfx_color){255, 255, 255, 200});
        rounded(g, (sl_gfx_rect){c->x, c->y, c->w, c->h}, 10, cal_blue);
        rounded(g, (sl_gfx_rect){c->x + 16, c->y + 15, 30, 30}, 15, cal_ink);
        draw_text(r, "A", c->x + 16 + (30 - text_width(r, "A", 24)) / 2,
                  centered_y(r, "A", 24, c->y + 15, 30, 30), 30, 34, 24, cal_blue);
        draw_text(r, c->label, c->x + 58, centered_y(r, c->label, 26, c->y, c->h, c->w - 64),
                  c->w - 64, c->h, 26, cal_ink);
    }

    /* Pie con ayudas de botones. */
    rect(g, (sl_gfx_rect){0, 668, 1280, 52}, (sl_gfx_color){8, 13, 21, 235});
    rect(g, (sl_gfx_rect){0, 668, 1280, 1}, (sl_gfx_color){255, 255, 255, 22});
    if (grid && sel)
        draw_text(r, meta, 48, centered_y(r, meta, 24, 668, 52, 500), 500, 44, 24, cal_muted);
    caldera_hint(r, "A",
                 !sl_ui_caldera_online(m)  ? "Despertar"
                 : sel && !sel->installed ? "Instalar"
                                          : "Jugar",
                 grid ? 470 : 400, 677, false);
    for (int i = 0; i < l->count; ++i) {
        const sl_control *c = &l->controls[i];
        const char *key = c->id == 30   ? "Y"
                          : c->id == 63 ? "+"
                          : c->id == 3  ? "X"
                          : c->id == 5  ? "B"
                                        : NULL;
        if (key)
            caldera_hint(r, key, c->label, c->x, c->y + 5, m->focus == c->id);
    }

    draw_caldera_cfg(r, m);
}
static void draw_scene(sl_ui_renderer *r, const sl_ui_model *m, const sl_debug_snapshot *d,
                       bool focused_scene) {
    const sl_layout *l = &m->layout;
    r->text_alpha = 1.f;
    sl_gfx_texture *previous_target = sl_gfx_get_target(r->renderer);
    sl_gfx_rect previous_viewport;
    sl_gfx_get_viewport(r->renderer, &previous_viewport);
    bool layer = false;
    if (r->caldera && m->caldera && !l->dialog &&
        (m->page == SL_CONNECTING || m->page == SL_STOPPING)) {
        draw_caldera_connecting(r, m);
        return;
    }
    if (!l->fullscreen && !l->dialog && sl_ui_caldera(m)) {
        (void)previous_target;
        (void)layer;
        (void)focused_scene;
        (void)d;
        draw_caldera(r, m);
        return;
    }
    if (!l->fullscreen && !l->dialog) {
        if (r->backdrop)
            sl_gfx_copy(r->renderer, r->backdrop, NULL, NULL);
        else
            rect(r->renderer, (sl_gfx_rect){0, 0, 1280, 720}, bg);
        launch_background(r, m);
    } else if (m->page == SL_STREAM) {
        launch_background(r, m);
    }
    if (l->dialog) {
        rect(r->renderer, (sl_gfx_rect){0, 0, 1280, 720},
             (sl_gfx_color){0, 0, 0, (Uint8)(130 * l->opacity)});
        layer = r->overlay && sl_gfx_target(r->renderer, r->overlay) == 0;
        if (layer) {
            sl_gfx_draw_color(r->renderer, 0, 0, 0, 0);
            sl_gfx_clear(r->renderer);
        } else {
            sl_gfx_rect viewport = {l->offset_x, l->offset_y, 1280, 720};
            sl_gfx_viewport(r->renderer, &viewport);
            r->text_alpha = l->opacity;
        }
        sl_gfx_rect box = {l->panel_x, l->panel_y, l->panel_w, l->panel_h};
        if (l->drawer) {
            rect(r->renderer, box, panel);
            rect(r->renderer, (sl_gfx_rect){box.x, 0, 1, 720}, (sl_gfx_color){60, 90, 130, 150});
            rect(r->renderer, (sl_gfx_rect){784, 139, 456, 1}, (sl_gfx_color){40, 56, 80, 255});
            draw_text(r, m->caldera ? "Caldera" : sl_tr(SL_T_BRAND), 784, 29, 440, 42, 24, muted);
        } else {
            for (int i = 20; i > 0; i -= 2)
                rounded(r->renderer,
                        (sl_gfx_rect){box.x - i, box.y - i + 8, box.w + i * 2, box.h + i * 2},
                        16 + i, (sl_gfx_color){0, 0, 0, 6});
            rounded(r->renderer, (sl_gfx_rect){box.x - 1, box.y - 1, box.w + 2, box.h + 2}, 17,
                    (sl_gfx_color){48, 70, 104, 255});
            rounded(r->renderer, box, 16, panel);
        }
    }
    if (l->title[0]) {
        if (!l->dialog) {
            draw_text(r, sl_tr(SL_T_BRAND), 52, centered_y(r, sl_tr(SL_T_BRAND), 28, 18, 44, 220),
                      220, 64, 28, fg);
            draw_text(r, sl_tr(SL_T_PROJECT_URL), 276,
                      centered_y(r, sl_tr(SL_T_PROJECT_URL), 24, 18, 44, 780), 780, 64, 24, muted);
            char version[64];
            snprintf(version, sizeof(version), sl_tr(SL_T_VERSION), NSL_APP_VERSION);
            int w = text_width(r, version, 24) + 32;
            rounded(r->renderer, (sl_gfx_rect){1228 - w, 23, w, 34}, 10,
                    (sl_gfx_color){38, 53, 68, 255});
            draw_text(r, version, 1244 - w, centered_y(r, version, 24, 23, 34, w), w, 48, 24,
                      muted);
            rect(r->renderer, (sl_gfx_rect){52, 76, 1176, 1}, (sl_gfx_color){78, 103, 124, 60});
        } else {
            int x = l->panel_x + 40, y = l->panel_y + (l->drawer ? 78 : 36);
            if (m->page == SL_STOPPING || m->page == SL_INSTALLING || m->page == SL_UPDATING) {
                int width = text_width(r, l->title, 36);
                draw_text(r, l->title, l->panel_x + (l->panel_w - width) / 2,
                          centered_y(r, l->title, 36, l->panel_y + 40, 64, l->panel_w - 80),
                          l->panel_w - 80, 68, 36, fg);
            } else
                draw_text(r, l->title, x, y, l->panel_w - 80, 68, l->drawer ? 36 : 40, fg);
        }
    }
    if (m->page == SL_HOME && !m->layout.dialog) {
        const sl_host_registry *hosts = &m->store.registry;
        const sl_host *host = hosts->selected >= 0 && hosts->selected < hosts->count
                                  ? &hosts->hosts[hosts->selected]
                                  : NULL;
        if (!sl_ui_adding_host(m) && host && !sl_ui_game_count(m)) {
            sl_gfx_color state = !sl_host_online(host, m->now) ? muted
                                 : host->paired                ? green
                                                               : amber;
            rounded(r->renderer, (sl_gfx_rect){588, 270, 104, 78}, 22, mix(bg, state, .13f));
            monitor(r->renderer, 615, 288, 50, state);
        }
        rect(r->renderer, (sl_gfx_rect){52, 612, 1176, 1}, (sl_gfx_color){78, 103, 124, 45});
    }
    if (m->page == SL_STOPPING || m->page == SL_INSTALLING || m->page == SL_UPDATING ||
        m->page == SL_CONNECTING || m->page == SL_NETWORK_TEST || m->page == SL_SAVING ||
        (m->page == SL_PAIRING && !sl_ui_pair_prompt_visible(m))) {
        int bar_y = (m->page == SL_STOPPING || m->page == SL_INSTALLING || m->page == SL_UPDATING)
                        ? l->panel_y + 140
                        : 426;
        rounded(r->renderer, (sl_gfx_rect){532, bar_y, 216, 3}, 1, (sl_gfx_color){45, 64, 81, 255});
        float phase = ((m->now - m->entered_at) % 1500) / 1500.f;
        float travel = phase < .5f ? phase * 2 : 2 - phase * 2;
        rounded(r->renderer, (sl_gfx_rect){532 + (int)(156 * travel), bar_y, 60, 3}, 1, accent);
    }
    for (int i = 0; i < l->label_count; ++i) {
        const sl_label *t = &l->labels[i];
        int x = t->x, width = l->dialog ? l->panel_x + l->panel_w - 40 - x : 1216 - x;
        if (t->after_previous && i > 0) {
            const sl_label *previous = &l->labels[i - 1];
            x = previous->x + text_width(r, previous->text, previous->size) + 16;
            width = 1216 - x;
        }
        if (t->center) {
            int measured = text_width(r, t->text, t->size);
            if (measured < 1152) {
                x = (t->center_x ? t->center_x : 640) - measured / 2;
                if (x < 52)
                    x = 52;
                if (x + measured > 1228)
                    x = 1228 - measured;
                width = measured + 2;
            }
        }
        if (m->page == SL_PAIRING && t->size == 72 && m->pairing_code[0]) {
            for (int digit = 0; digit < 4; ++digit) {
                int dx = 430 + digit * 108;
                rounded(r->renderer, (sl_gfx_rect){dx, 322, 96, 104}, 12, mix(panel, amber, .13f));
                char value[] = {m->pairing_code[digit], 0};
                draw_text(r, value, dx + (96 - text_width(r, value, 72)) / 2,
                          centered_y(r, value, 72, 322, 104, 96), 96, 114, 72, amber);
            }
        } else if (!strcmp(t->text, sl_tr(SL_T_CONFIRM_KEY))) {
            badge(r, "A", x, 647, muted);
            draw_text(r, sl_tr(SL_T_CONFIRM), x + 48,
                      centered_y(r, sl_tr(SL_T_CONFIRM), 26, 632, 64, width - 48), width - 48, 70,
                      26, fg);
        } else
            draw_text(r, t->text, x, t->y, width,
                      t->after_previous ? t->size + 10 : t->size * 2 + 22, t->size,
                      t->muted     ? muted
                      : t->pairing ? amber
                                   : fg);
    }
    for (int i = 0; i < l->count; ++i) {
        const sl_control *c = &l->controls[i];
        if (c->id >= SL_CALDERA_PC_ID - 1)
            continue; /* Van en la hoja de PCs. */
        sl_gfx_rect box = {c->x, c->y, c->w, c->h};
        bool card = c->action == SL_RECENT;
        sl_gfx_rect viewport = {40, SL_CARD_Y - 8, 1200, SL_CARD_HEIGHT + 16}, clip;
        if (card) {
            if (!sl_gfx_intersect(&box, &viewport, &clip))
                continue;
            sl_gfx_clip(r->renderer, &clip);
        }
        bool tab = c->action == SL_SELECT_HOST;
        bool footer = c->label[0] && c->label[1] == ' ' && c->label[2] == ' ';
        bool shoulder = c->action == SL_PREV_HOST || c->action == SL_NEXT_HOST;
        bool focused = focused_scene && c->id == m->focus && !c->disabled;
        bool menu_row = l->drawer && !footer;
        if (c->kind == SL_CONTROL_CHECKBOX) {
            int cx = box.x, cy = box.y + (box.h - 26) / 2;
            rounded(r->renderer, (sl_gfx_rect){cx, cy, 26, 26}, 4,
                    m->skip_update ? accent : muted);
            if (m->skip_update) {
                line(r->renderer, cx + 6, cy + 13, cx + 11, cy + 18, bg);
                line(r->renderer, cx + 11, cy + 18, cx + 20, cy + 8, bg);
            } else
                rounded(r->renderer, (sl_gfx_rect){cx + 2, cy + 2, 22, 22}, 2, panel);
            draw_text(r, c->label, cx + 42,
                      centered_y(r, c->label, 24, box.y, box.h, box.w - 42),
                      box.w - 42, box.h, 24, fg);
            continue;
        }
        bool disabled_submenu = c->disabled && c->kind == SL_CONTROL_SUBMENU;
        sl_gfx_color disabled_ink = {102, 109, 122, 255};
        sl_gfx_color role = action_color(c->action);
        if (tab) {
            const sl_host *host = c->arg >= 0 && c->arg < m->store.registry.count
                                      ? &m->store.registry.hosts[c->arg]
                                      : NULL;
            bool online = sl_host_online(host, m->now);
            sl_gfx_color status = !host ? accent : !online ? muted : host->paired ? green : amber;
            sl_gfx_color ink = !host                      ? (c->primary ? accent : fg)
                               : !online || !host->paired ? status
                               : c->primary               ? accent
                                                          : fg;
            char name[192];
            snprintf(name, sizeof(name), "%s%s", host ? "" : "+  ", c->label);
            int name_width = text_width(r, name, 30);
            if (name_width > box.w - 60)
                name_width = box.w - 60;
            int name_x = box.x + (box.w - name_width) / 2;
            if (host)
                rounded(r->renderer, (sl_gfx_rect){name_x - 24, box.y + (box.h - 12) / 2, 12, 12},
                        6, status);
            if (c->primary)
                rounded(r->renderer, (sl_gfx_rect){box.x + 28, box.y + box.h - 4, box.w - 56, 4}, 2,
                        ink);
            sl_gfx_clip(r->renderer, &box);
            draw_text(r, name, name_x, centered_y(r, name, 30, box.y, box.h, name_width),
                      name_width + 2, box.h, 30, ink);
            sl_gfx_clip(r->renderer, NULL);
            continue;
        }
        if (c->action == SL_START &&
            !m->store.registry
                 .hosts[m->store.registry.selected >= 0 ? m->store.registry.selected : 0]
                 .paired)
            role = amber;
        bool plain =
            tab || (footer && !c->primary) || shoulder || (c->action == SL_START && !c->primary);
        sl_gfx_color ink = fg; /* Caldera: siempre texto claro; la selección es azul. */
        if (l->compact) {
            /* Azul = la acción A rotulada. */
            rounded(r->renderer, box, 12, c->primary ? accent : (sl_gfx_color){34, 46, 66, 255});
        } else if (card) {
            ink = fg;
            rounded(r->renderer, box, 14, focused ? (sl_gfx_color){36, 56, 86, 255} : panel);
        } else if (menu_row) {
            if (focused)
                rounded(r->renderer, box, 12, accent);
            if (c->kind == SL_CONTROL_RADIO) {
                int x = box.x + 23, y = box.y + (box.h - 26) / 2;
                sl_gfx_color surface = focused ? accent : panel;
                sl_gfx_color ring = focused ? fg : muted;
                rounded(r->renderer, (sl_gfx_rect){x, y, 26, 26}, 13, ring);
                rounded(r->renderer, (sl_gfx_rect){x + 2, y + 2, 22, 22}, 11, surface);
                if (c->arg == (c->action == SL_SET_RESOLUTION  ? (int)m->resolution
                               : c->action == SL_SET_LANGUAGE  ? (int)sl_i18n_language()
                               : c->action == SL_SET_GUIDE_KEY ? (int)m->guide_key
                               : c->action == SL_SET_BANDWIDTH ? (int)m->store.bitrate_kbps
                                                               : (int)m->store.quality))
                    rounded(r->renderer, (sl_gfx_rect){x + 6, y + 6, 14, 14}, 7,
                            focused ? fg : accent);
            } else {
                sl_gfx_color tile = mix(panel, role, .16f);
                int tile_y = box.y + (box.h - 44) / 2;
                rounded(r->renderer, (sl_gfx_rect){box.x + 14, tile_y, 44, 44}, 10, tile);
                action_icon(r->renderer, c->action, box.x + 21, tile_y + 7, role);
            }
        } else if (!plain || focused) {
            sl_gfx_color fill = focused              ? accent
                                : c->primary && !tab ? accent
                                                     : (sl_gfx_color){34, 46, 66, 255};
            if (c->primary && !tab)
                fill = focused ? mix(accent, fg, .22f) : accent;
            if (disabled_submenu)
                fill = (sl_gfx_color){18, 26, 38, 255};
            rounded(r->renderer, box, c->action == SL_RECENT ? 14 : 9, fill);
        }
        int size = c->action == SL_RECENT ? 30 : footer ? 26 : 30;
        const char *label = footer ? c->label + 3 : c->label;
        if (c->disabled)
            ink = disabled_submenu ? disabled_ink : muted;
        int x = c->x + (menu_row ? 78 : 24), width = c->w - (menu_row ? 110 : 48);
        bool centered = l->compact || tab || c->action == SL_START || c->action == SL_DIGIT ||
                        c->action == SL_SUBMIT || c->action == SL_ERASE || shoulder || footer;
        int value_width = c->value[0] ? text_width(r, c->value, 24) : 0;
        int label_width = width - (c->kind == SL_CONTROL_TOGGLE ? 64 : 28);
        if (value_width)
            label_width -= value_width + 16;
        if (menu_row)
            width = label_width;
        int measured = text_width(r, label, size);
        if (footer) {
            int group = measured + 48;
            x = c->x + (c->w - group) / 2;
            char key[2] = {c->label[0], 0};
            badge(r, key, x, c->y + (c->h - 34) / 2, c->primary || focused ? bg : muted);
            x += 48;
            width = measured + 2;
        } else if (shoulder) {
            width = c->w - 8;
            rounded(r->renderer, (sl_gfx_rect){box.x + 8, box.y + (box.h - 32) / 2, box.w - 16, 32},
                    9, muted);
            ink = bg;
            x = c->x + (c->w - measured) / 2;
        } else if (centered && !tab && measured < width) {
            x = c->x + (c->w - measured) / 2;
            width = measured + 2;
        }
        int y = centered_y(r, label, size, c->y, c->h, width);
        /* Left-aligned rows render their value below, beside the chevron. */
        if (value_width && centered)
            draw_text(r, c->value, box.x + box.w - 52 - value_width,
                      centered_y(r, c->value, 24, box.y, box.h, value_width + 2), value_width + 2,
                      box.h, 24, focused ? fg : muted);
        if (c->action == SL_RECENT) {
            sl_gfx_color game_color = c->disabled ? muted : c->arg % 2 ? amber : violet;
            sl_gfx_rect art = {box.x + 8, box.y + 8, box.w - 16, box.h - 72};
            rounded(r->renderer, art, 10, mix(panel, game_color, .16f));
            if (!c->disabled)
                play_icon(r->renderer, box.x + box.w / 2 - 10, box.y + art.h / 2, 28, game_color);
            int selected = m->store.registry.selected;
            if (selected >= 0 && selected < m->store.registry.count && c->arg < SL_RECENT_LIMIT)
                draw_cover(r, m->store.registry.hosts[selected].games[c->arg].id, art, m->now,
                           c->disabled);
            if (c->disabled)
                rounded(r->renderer, art, 10, (sl_gfx_color){24, 24, 24, 112});
            if (selected >= 0 && selected < m->store.registry.count && c->arg < SL_RECENT_LIMIT)
                label =
                    localized_title(r, m->store.registry.hosts[selected].games[c->arg].id, label);
            float alpha = r->text_alpha;
            if (c->disabled)
                r->text_alpha *= .7f;
            card_title(r, label, (sl_gfx_rect){box.x + 24, box.y + box.h - 62, box.w - 48, 54},
                       viewport, focused, m);
            r->text_alpha = alpha;
            continue;
        } else if (!centered && !footer) {
            if (!menu_row)
                width -= 28;
            if (c->kind == SL_CONTROL_TOGGLE) {
                bool enabled = c->action == SL_FEC            ? m->store.unreliable_fec
                               : c->action == SL_UPDATE_CHECK ? m->update_check
                                                              : m->store.sound;
                sl_gfx_color track = enabled ? (focused ? fg : accent) : muted;
                int tx = box.x + box.w - 74, ty = box.y + (box.h - 28) / 2;
                rounded(r->renderer, (sl_gfx_rect){tx, ty, 50, 28}, 14, track);
                rounded(r->renderer, (sl_gfx_rect){tx + (enabled ? 25 : 3), ty + 3, 22, 22}, 11,
                        bg);
            } else if (c->kind == SL_CONTROL_SUBMENU && !c->disabled)
                chevron(r->renderer, box.x + box.w - 35, box.y + box.h / 2, focused ? fg : muted);
            if (value_width) {
                int value_x = box.x + box.w - 56 - value_width;
                draw_text(r, c->value, value_x,
                          centered_y(r, c->value, 24, c->y, c->h, value_width + 2), value_width + 2,
                          c->h, 24, disabled_submenu ? disabled_ink : focused ? fg : muted);
            }
        }
        sl_gfx_clip(r->renderer, card ? &clip : &box);
        draw_text(r, label, x, y, width, c->y + c->h - 8 - y, size, ink);
        sl_gfx_clip(r->renderer, NULL);
    }
    if (focused_scene && r->focus_valid && m->page != SL_STREAM && !l->dialog) {
        sl_gfx_frect f = r->focus_box;
        sl_gfx_draw_color(r->renderer, accent.r, accent.g, accent.b, 210);
        /* Only the focus indicator moves; control layout and hit testing stay fixed. */
        sl_gfx_rect b = {(int)f.x - 3, (int)f.y - 3, (int)f.w + 6, (int)f.h + 6};
        sl_gfx_rect viewport = {40, SL_CARD_Y - 8, 1200, SL_CARD_HEIGHT + 16};
        if (m->page == SL_HOME && !sl_ui_adding_host(m))
            sl_gfx_clip(r->renderer, &viewport);
        outline(r, b);
        sl_gfx_clip(r->renderer, NULL);
    }

    if (l->dialog) {
        if (layer) {
            sl_gfx_target(r->renderer, previous_target);
            sl_gfx_viewport(r->renderer, &previous_viewport);
            sl_gfx_texture_alpha(r->overlay, l->drawer ? 255 : (Uint8)(255 * l->opacity));
            sl_gfx_rect destination = {l->offset_x, l->offset_y, 1280, 720};
            sl_gfx_copy(r->renderer, r->overlay, NULL, &destination);
        } else
            sl_gfx_viewport(r->renderer, &previous_viewport);
        r->text_alpha = 1.f;
    }

    if (m->page == SL_STREAM && m->now >= m->stream_started_at) {
        uint64_t elapsed = m->now - m->stream_started_at;
        if (elapsed < 4200) {
            Uint8 alpha = elapsed < 2800 ? 255 : (Uint8)((4200 - elapsed) * 255 / 1400);
            const char *before = "Menú:", *after = "a la vez";
            int before_w = text_width(r, before, 26), after_w = text_width(r, after, 26);
            int total = before_w + after_w + 96 + 32 + 48;
            int left = (1280 - total) / 2;
            rounded(r->renderer, (sl_gfx_rect){left, 592, total, 64}, 18,
                    (sl_gfx_color){17, 24, 35, (Uint8)(alpha * 220 / 255)});
            sl_gfx_color ink = fg;
            ink.a = alpha;
            int x = left + 24;
            draw_text(r, before, x, centered_y(r, before, 26, 592, 64, before_w + 2), before_w + 2,
                      70, 26, ink);
            x += before_w + 16;
            badge(r, "−", x, 607, ink);
            badge(r, "+", x + 46, 607, ink);
            x += 96 + 16;
            draw_text(r, after, x, centered_y(r, after, 26, 592, 64, after_w + 2), after_w + 2, 70,
                      26, ink);
        }
    }

#if NSL_DIAGNOSTICS
    if (m->debug && m->streaming && m->page == SL_STREAM) {
        rect(r->renderer, (sl_gfx_rect){24, 24, 640, 320}, panel);
        draw_text(r, d->title[0] ? d->title : sl_tr(SL_T_DIAGNOSTICS), 44, 42, 600, 38, 24, muted);
        const char *names[] = {sl_tr(SL_T_PRESENTATION),  sl_tr(SL_T_LOCAL_VIDEO),
                               sl_tr(SL_T_DECODE_UPLOAD), sl_tr(SL_T_AUDIO_BUFFER),
                               sl_tr(SL_T_HID_QUEUE),     sl_tr(SL_T_MAX_ACK)};
        for (int i = 0; i < 6; ++i) {
            draw_text(r, names[i], 44, 90 + i * 36, 310, 34, 24, fg);
            draw_text(r, d->values[i][0] ? d->values[i] : "—", 370, 90 + i * 36, 274, 34, 24, fg);
        }
        if (m->now > d->sampled_at + 3000)
            draw_text(r, sl_tr(SL_T_STALE), 44, 304, 400, 32, 24, muted);
    }
#else
    (void)d;
#endif
}
void sl_ui_renderer_set_caldera(sl_ui_renderer *r, sl_caldera *caldera) {
    if (r->caldera != caldera)
        for (int i = 0; i < CALDERA_ART; ++i) {
            sl_gfx_destroy_texture(r->cal_art[i].texture);
            r->cal_art[i].texture = NULL;
            r->cal_art[i].appid = 0;
        }
    r->caldera = caldera;
}
void sl_ui_renderer_set_artwork(sl_ui_renderer *r, sl_artwork *artwork) {
    r->artwork = artwork;
}
void sl_ui_renderer_draw(sl_ui_renderer *r, const sl_ui_model *m, const sl_debug_snapshot *d) {
    animate_focus(r, m);
    if (m->layout.dialog) {
        *r->base_ui = *m;
        r->base_ui->leaving = false;
        r->base_ui->entered_at = 0;
        if (!m->streaming) {
            r->base_ui->page = SL_HOME;
            sl_ui_layout(r->base_ui);
            draw_scene(r, r->base_ui, d, false);
        }
        /* A confirmation keeps the menu it belongs to underneath it. */
        if (m->depth) {
            r->base_ui->page = m->stack[m->depth - 1];
            sl_ui_layout(r->base_ui);
            if (r->base_ui->layout.drawer) {
                r->base_ui->layout.opacity = 1.f;
                r->base_ui->layout.offset_x = 0;
                draw_scene(r, r->base_ui, d, false);
            }
        }
    }
    draw_scene(r, m, d, true);
    if (m->page == SL_HOME) {
        draw_caldera_pcs(r, m);
        draw_caldera_notice(r, m);
    }
}
void sl_ui_renderer_destroy(sl_ui_renderer *r) {
    if (!r)
        return;
    for (int i = 0; i < 8; ++i) {
        sl_gfx_destroy_texture(r->covers[i].texture);
        sl_gfx_destroy_texture(r->covers[i].blurred);
        sl_gfx_destroy_texture(r->covers[i].grayscale);
    }
    for (int i = 0; i < CALDERA_ART; ++i)
        sl_gfx_destroy_texture(r->cal_art[i].texture);
    sl_gfx_destroy_texture(r->cal_soft);
    sl_gfx_destroy_texture(r->overlay);
    free(r->base_ui);
    sl_gfx_destroy_texture(r->backdrop);
    sl_gfx_destroy_texture(r->outline);
    for (int i = 0; i < 512; ++i)
        sl_gfx_destroy_texture(r->cache[i].texture);
    for (int f = 0; f < 3; ++f)
        for (int s = 0; s < 9; ++s)
            if (r->fonts[f][s])
                TTF_CloseFont(r->fonts[f][s]);
    free(r);
    TTF_Quit();
}
