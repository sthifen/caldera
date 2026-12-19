#include "ui_model.h"
#include "services/i18n.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void page(sl_ui_model *m, sl_page p) {
    m->leaving = false;
    m->games_dragging = false;
    m->page = p;
    m->ending_game = false;
    m->cancel_only_error = false;
    m->focus = 0;
    m->entered_at = m->now;
}
static void push(sl_ui_model *m, sl_page p) {
    if (m->depth < 8) {
        m->focus_stack[m->depth] = m->focus;
        m->stack[m->depth++] = m->page;
    }
    page(m, p);
}
static void back_now(sl_ui_model *m) {
    int focus = m->depth ? m->focus_stack[m->depth - 1] : 0;
    page(m, m->depth ? m->stack[--m->depth] : (m->streaming ? SL_STREAM : SL_HOME));
    m->focus = focus;
    /* The parent was already visible beneath the departing overlay. */
    m->entered_at = m->now >= 220 ? m->now - 220 : 0;
}
float sl_ui_overlay_opacity(const sl_ui_model *m) {
    uint64_t start = m->page == SL_PAIRING ? m->pair_code_at + 1800 : m->entered_at;
    float t = m->now >= start ? (m->now - start) / 220.f : 0.f;
    if (t > 1.f)
        t = 1.f;
    float value = 1.f - (1.f - t) * (1.f - t) * (1.f - t);
    if (m->leaving) {
        t = m->now >= m->leave_at ? (m->now - m->leave_at) / 160.f : 0.f;
        if (t > 1.f)
            t = 1.f;
        value = m->leave_opacity * (1.f - t * t);
    }
    return value;
}
static void back(sl_ui_model *m) {
    if (m->layout.dialog) {
        m->leave_opacity = sl_ui_overlay_opacity(m);
        m->leave_at = m->now;
        m->leaving = true;
    } else
        back_now(m);
}
static sl_host *selected(sl_ui_model *m) {
    int i = m->store.registry.selected;
    return !sl_ui_adding_host(m) && i >= 0 && i < m->store.registry.count
               ? &m->store.registry.hosts[i]
               : NULL;
}
bool sl_ui_adding_host(const sl_ui_model *m) {
    return m->adding_host || !m->store.registry.count;
}
sl_discovery_source sl_ui_host_source(const sl_ui_model *m, const sl_host *h) {
    if (!sl_host_online(h, m->now))
        return SL_DISCOVERY_NONE;
    for (unsigned i = 0; i < SL_HOST_LIMIT; ++i)
        if (m->discoveries[i].host_id == h->id)
            return m->discoveries[i].source;
    return SL_DISCOVERY_UNKNOWN;
}
int sl_ui_game_count(const sl_ui_model *m) {
    int selected = m->store.registry.selected;
    if (sl_ui_adding_host(m) || selected < 0 || selected >= m->store.registry.count)
        return 0;
    const sl_host *h = &m->store.registry.hosts[selected];
    if (!h->paired)
        return 0;
    int n = 0;
    while (n < SL_RECENT_LIMIT && h->games[n].id)
        ++n;
    return n;
}
bool sl_ui_caldera(const sl_ui_model *m) {
    if (m->page != SL_HOME || sl_ui_adding_host(m) || !m->caldera || !m->caldera->count)
        return false;
    int i = m->store.registry.selected;
    if (i < 0 || i >= m->store.registry.count)
        return false;
    const sl_host *h = &m->store.registry.hosts[i];
    return h->paired && h->id == m->caldera->host_id;
}
/* Inicio: instalados (ya vienen por última vez jugado). Biblioteca: todos. */
int sl_ui_caldera_view(const sl_ui_model *m, int *out, int capacity) {
    if (!m->caldera)
        return 0;
    int n = 0;
    for (int i = 0; i < m->caldera->count && n < capacity; ++i)
        if (m->caldera_tab == 1 || m->caldera->games[i].installed)
            out[n++] = i;
    return n;
}
const sl_caldera_game *sl_ui_caldera_selected(const sl_ui_model *m) {
    int view[SL_CALDERA_MAX];
    int n = sl_ui_caldera_view(m, view, SL_CALDERA_MAX);
    if (!n)
        return NULL;
    int sel = m->caldera_sel < 0 ? 0 : m->caldera_sel >= n ? n - 1 : m->caldera_sel;
    return &m->caldera->games[view[sel]];
}
static void start(sl_ui_model *m, int game, bool test_only);
static void start_id(sl_ui_model *m, int game, uint64_t game_id, bool test_only);
static void caldera_play(sl_ui_model *m);
static void emit(sl_ui_model *m, sl_command_type type);
bool sl_ui_caldera_online(const sl_ui_model *m) {
    int i = m->store.registry.selected;
    return i >= 0 && i < m->store.registry.count &&
           sl_host_online(&m->store.registry.hosts[i], m->now);
}
/* La PC está encendida pero abriendo Steam en Modo Switch. */
bool sl_ui_caldera_preparing(const sl_ui_model *m) {
    return m->caldera && m->caldera->config.valid && m->caldera->config.preparing;
}
bool sl_ui_caldera_waiting(const sl_ui_model *m) {
    if (!m->caldera_on || m->page != SL_HOME || sl_ui_adding_host(m) || sl_ui_caldera(m))
        return false;
    const sl_host *h = &m->store.registry.hosts[m->store.registry.selected];
    return h->paired && sl_host_online(h, m->now) && m->caldera_wait_host == h->id &&
           m->now - m->caldera_wait_at < 35000;
}
static void caldera_notice(sl_ui_model *m, const char *text) {
    snprintf(m->caldera_notice, sizeof(m->caldera_notice), "%s", text);
    m->caldera_notice_at = m->now;
}
static int caldera_count(const sl_ui_model *m) {
    int view[SL_CALDERA_MAX];
    return sl_ui_caldera_view(m, view, SL_CALDERA_MAX);
}
static float caldera_grid_limit(const sl_ui_model *m, int n) {
    int rows = (n + SL_CALDERA_GRID_COLS - 1) / SL_CALDERA_GRID_COLS;
    float content = SL_CALDERA_GRID_TOP + rows * SL_CALDERA_GRID_ROW + 24.f;
    (void)m;
    return fmaxf(0.f, content - 660.f);
}
static void caldera_select(sl_ui_model *m, int index) {
    int n = caldera_count(m);
    if (!n)
        return;
    if (index < 0)
        index = 0;
    if (index >= n)
        index = n - 1;
    if (index != m->caldera_sel)
        m->caldera_sel_at = m->now;
    m->caldera_sel = index;
    m->focus = SL_CALDERA_CARD_ID + index;
    if (m->caldera_tab == 1) {
        /* Cuadrícula: la fila elegida a la vista, con algo de aire. */
        float top = SL_CALDERA_GRID_TOP + (index / SL_CALDERA_GRID_COLS) * SL_CALDERA_GRID_ROW;
        if (top - 40.f < m->caldera_target + SL_CALDERA_GRID_TOP)
            m->caldera_target = top - 40.f - SL_CALDERA_GRID_TOP;
        if (top + SL_CALDERA_GRID_H + 30.f > m->caldera_target + 660.f)
            m->caldera_target = top + SL_CALDERA_GRID_H + 30.f - 660.f;
        m->caldera_target = fmaxf(0.f, fminf(caldera_grid_limit(m, n), m->caldera_target));
    }
}
/* Ancho extra de una tarjeta según su distancia a la selección animada (efecto dock). */
static float caldera_grow(float distance) {
    float t = fmaxf(0.f, 1.f - fabsf(distance));
    return t * t * (3.f - 2.f * t);
}
void sl_ui_caldera_card(const sl_ui_model *m, int i, int *x, int *y, int *w, int *h) {
    if (m->caldera_tab == 1) {
        *w = SL_CALDERA_GRID_W;
        *h = SL_CALDERA_GRID_H;
        *x = SL_CALDERA_GRID_LEFT + (i % SL_CALDERA_GRID_COLS) * (SL_CALDERA_GRID_W + SL_CALDERA_GRID_GAP);
        *y = SL_CALDERA_GRID_TOP + (i / SL_CALDERA_GRID_COLS) * SL_CALDERA_GRID_ROW -
             (int)m->caldera_scroll;
        return;
    }
    float pos = m->caldera_pos;
    float extra = SL_CALDERA_SEL_W - SL_CALDERA_CARD_W;
    /* Suma de lo que crecieron las tarjetas anteriores. */
    float before = 0.f;
    int first = (int)floorf(pos) - 1;
    for (int j = first < 0 ? 0 : first; j < i && j <= first + 3; ++j)
        before += caldera_grow(j - pos) * extra;
    if (i > first + 3)
        before = extra; /* Lejos a la derecha: ya pasó todo el crecimiento. */
    /* La selección se queda en la tercera posición; la fila se desliza. */
    float scroll = fmaxf(0.f, pos - 2.f) * (SL_CALDERA_CARD_W + SL_CALDERA_GAP);
    float g = caldera_grow(i - pos);
    *w = (int)(SL_CALDERA_CARD_W + extra * g + .5f);
    *h = (int)(SL_CALDERA_CARD_H + (SL_CALDERA_SEL_H - SL_CALDERA_CARD_H) * g + .5f);
    *x = (int)(SL_CALDERA_LEFT + i * (SL_CALDERA_CARD_W + SL_CALDERA_GAP) + before - scroll + .5f);
    *y = SL_CALDERA_ROW_BOTTOM - *h;
}
float sl_ui_scroll_limit(const sl_ui_model *m) {
    int width = sl_ui_game_count(m) * SL_CARD_STEP - (SL_CARD_STEP - SL_CARD_WIDTH);
    return width > SL_GAMES_WIDTH ? (float)(width - SL_GAMES_WIDTH) : 0.f;
}
static float clamp_scroll(sl_ui_model *m, float value) {
    return fmaxf(0.f, fminf(sl_ui_scroll_limit(m), value));
}
static void show_game(sl_ui_model *m, int index) {
    float left = index * SL_CARD_STEP, right = left + SL_CARD_WIDTH;
    m->games_dragging = false;
    if (left < m->games_target)
        m->games_target = left;
    if (right > m->games_target + SL_GAMES_WIDTH)
        m->games_target = right - SL_GAMES_WIDTH;
    m->games_target = clamp_scroll(m, m->games_target);
}
void sl_ui_drag_games(sl_ui_model *m, float delta) {
    if (m->page != SL_HOME || !sl_ui_game_count(m))
        return;
    m->games_dragging = true;
    m->games_scroll = clamp_scroll(m, m->games_scroll + delta);
    m->games_target = m->games_scroll;
    sl_ui_layout(m);
}
void sl_ui_release_games(sl_ui_model *m, float velocity) {
    if (!m->games_dragging)
        return;
    m->games_dragging = false;
    float projected = clamp_scroll(m, m->games_scroll + velocity * 160.f);
    float before = clamp_scroll(m, floorf(projected / SL_CARD_STEP) * SL_CARD_STEP);
    float after = clamp_scroll(m, ceilf(projected / SL_CARD_STEP) * SL_CARD_STEP);
    m->games_target = projected - before < after - projected ? before : after;
    int index = (int)ceilf(m->games_target / SL_CARD_STEP);
    int count = sl_ui_game_count(m);
    if (count) {
        if (index >= count)
            index = count - 1;
        m->focus = 40 + index;
    }
    sl_ui_layout(m);
}
void sl_ui_init(sl_ui_model *m, const sl_auth_store *s) {
    memset(m, 0, sizeof(*m));
    m->store = *s;
    m->page = SL_HOME;
    m->network_ok = true;
    m->update_check = true;
    m->guide_key = SL_GUIDE_KEY_CAPTURE;
    sl_ui_layout(m);
}
void sl_ui_error(sl_ui_model *m, const char *message) {
    /* This owner requires acknowledgement before cancellation. An unrelated
     * queued error must not replace its dialog with generic Retry controls. */
    if (m->cancel_only_error)
        return;
    bool ending_game = m->ending_game;
    snprintf(m->error, sizeof(m->error), "%s", message);
    page(m, SL_ERROR);
    m->ending_game = ending_game; /* keep the failed operation, not just launch intent */
    sl_ui_layout(m);
}
bool sl_ui_remote(const sl_ui_model *m) {
    return m->streaming && m->page == SL_STREAM;
}
void sl_ui_connected(sl_ui_model *m) {
    m->had_stream = true;
    m->streaming = true;
    m->stream_started_at = m->now;
    m->debug = false;
    m->depth = 0;
    page(m, SL_STREAM);
    sl_ui_layout(m);
}
void sl_ui_stopped(sl_ui_model *m, bool unexpected) {
    bool failed = m->page == SL_ERROR;
    if (m->ending_game && !unexpected)
        ++m->generation; /* retire late errors from the completed end-game operation */
    m->streaming = false;
    m->debug = false;
    m->depth = 0;
    if (m->closing)
        page(m, SL_CLOSING);
    else if (failed) {
        /* The lifecycle owner also stops a failed request. Its cleanup ACK
         * must not dismiss the error before the user can read or retry it. */
    } else if (unexpected)
        sl_ui_error(m, sl_tr(SL_T_DISCONNECTED));
    else if (m->intent.test_only) {
        page(m, SL_NETWORK_SETTINGS);
        m->depth = 2;
        m->stack[0] = SL_HOME;
        m->stack[1] = SL_SETTINGS;
        m->focus_stack[0] = 0;
        m->focus_stack[1] = 101;
        m->focus = 102;
    } else
        page(m, SL_HOME);
    sl_ui_layout(m);
}
static void caldera_pc_tick(sl_ui_model *m);
void sl_ui_tick(sl_ui_model *m, uint64_t now) {
    float dt = now >= m->now ? fminf((float)(now - m->now), 64.f) : 0.f;
    m->now = now;
    if (m->page == SL_HOME && !m->games_dragging) {
        m->games_target = clamp_scroll(m, m->games_target);
        m->games_scroll += (m->games_target - m->games_scroll) * (1.f - expf(-dt / 65.f));
        if (fabsf(m->games_target - m->games_scroll) < .25f)
            m->games_scroll = m->games_target;
    }
    if (m->page == SL_HOME) {
        /* Suavizado exponencial tipo macOS: rápido al inicio, se asienta sin rebote. */
        float k = 1.f - expf(-dt / 85.f);
        m->caldera_scroll += (m->caldera_target - m->caldera_scroll) * k;
        if (fabsf(m->caldera_target - m->caldera_scroll) < .25f)
            m->caldera_scroll = m->caldera_target;
        m->caldera_pos += ((float)m->caldera_sel - m->caldera_pos) * k;
        if (fabsf((float)m->caldera_sel - m->caldera_pos) < .002f)
            m->caldera_pos = (float)m->caldera_sel;
    }
    if (m->caldera && m->caldera_cfg && now - m->caldera_cfg_sent_at > 2500)
        m->caldera_cfg_pc = m->caldera->config; /* Lo que de verdad quedó en la PC. */
    if (m->caldera && m->caldera->settings.rev &&
        m->caldera->settings.rev != m->caldera_settings_rev && !m->streaming &&
        m->page == SL_HOME && m->command.type == SL_CMD_NONE) {
        /* Ajustes de transmisión elegidos en la app de escritorio. */
        const sl_caldera_settings *v = &m->caldera->settings;
        m->caldera_settings_rev = v->rev;
        bool changed = false;
        if (v->quality <= 2 && v->quality != m->store.quality) {
            m->store.quality = v->quality;
            changed = true;
        }
        if (sl_bitrate_valid(v->bitrate_kbps) && v->bitrate_kbps != m->store.bitrate_kbps) {
            m->store.bitrate_kbps = v->bitrate_kbps;
            changed = true;
        }
        if (v->fec != m->store.unreliable_fec) {
            m->store.unreliable_fec = v->fec;
            changed = true;
        }
        if (sl_resolution_valid(v->resolution) && (sl_resolution)v->resolution != m->resolution) {
            m->resolution = (sl_resolution)v->resolution;
            changed = true;
        }
        if (changed) {
            emit(m, SL_CMD_SAVE);
            caldera_notice(m, "Ajustes de la PC aplicados");
        }
    }
    if (m->caldera) {
        bool online = sl_ui_caldera_online(m);
        if (online && !m->caldera_was_online)
            m->caldera_online_at = now;
        m->caldera_was_online = online;
        if (m->caldera_waking && m->page == SL_HOME) {
            /* Steam tarda unos segundos en estar listo después de despertar. */
            if (sl_ui_caldera_preparing(m)) {
                m->caldera_wake_at = m->caldera_online_at = now; /* Esperar a Steam. */
                if (now - m->caldera_notice_at > 2500 ||
                    strcmp(m->caldera_notice, "Abriendo Steam en la PC…"))
                    caldera_notice(m, "Abriendo Steam en la PC…");
            } else if (online && now - m->caldera_online_at > 4000) {
                uint32_t appid = m->caldera_wake_appid;
                m->caldera_waking = false;
                m->caldera_notice[0] = 0;
                if (appid == UINT32_MAX)
                    start(m, -1, false);
                else
                    caldera_play(m); /* Vuelve a mirar: jugar o instalar. */
            } else if (now - m->caldera_wake_at > 90000) {
                m->caldera_waking = false;
                caldera_notice(m, "La PC no respondió");
            } else if (!online && now - m->caldera_wake_sent_at > 8000) {
                m->caldera_wake_sent_at = now; /* Reintento. */
                m->caldera_request = SL_CALDERA_REQ_WAKE;
            }
        }
    }
    caldera_pc_tick(m);
    if (m->leaving && now >= m->leave_at + 160)
        back_now(m);
    /* Offer a found update once, when nothing else is in progress. */
    if (m->update_version[0] && strcmp(m->update_version, m->ignored_update_version) &&
        !m->update_offered && m->page == SL_HOME && !m->depth &&
        !m->streaming && !m->leaving && !m->closing) {
        m->update_offered = true;
        m->skip_update = false;
        push(m, SL_UPDATE);
    }
    sl_ui_layout(m);
}
bool sl_ui_take_command(sl_ui_model *m, sl_command *out) {
    if (m->command.type == SL_CMD_NONE)
        return false;
    *out = m->command;
    memset(&m->command, 0, sizeof(m->command));
    return true;
}
static void emit(sl_ui_model *m, sl_command_type type) {
    m->intent.generation = m->generation;
    m->command = m->intent;
    m->command.type = type;
    m->command.generation = m->generation;
    m->command.quality = m->store.quality;
    m->command.bitrate_kbps = m->store.bitrate_kbps;
    m->command.unreliable_fec = m->store.unreliable_fec;
    m->command.resolution = m->resolution;
    m->command.language = sl_i18n_language();
    m->command.update_check = m->update_check;
    m->command.guide_key = m->guide_key;
}
static void start_id(sl_ui_model *m, int game, uint64_t game_id, bool test_only) {
    sl_host *h = selected(m);
    if (!h || !sl_host_online(h, m->now))
        return;
    m->had_stream = false;
    m->launch_at = m->now;
    memset(&m->launch_card, 0, sizeof(m->launch_card));
    if (game >= 0)
        for (int i = 0; i < m->layout.count; ++i)
            if (m->layout.controls[i].action == SL_RECENT && m->layout.controls[i].arg == game)
                m->launch_card = m->layout.controls[i];
    m->generation++;
    memset(&m->intent, 0, sizeof(m->intent));
    m->intent.host = *h;
    m->intent.generation = m->generation;
    m->intent.test_only = test_only;
    m->caldera_linking = m->caldera_on && !h->paired && !test_only;
    if (game_id && h->paired)
        m->intent.game_id = game_id;
    else if (game >= 0 && game < SL_RECENT_LIMIT && h->paired)
        m->intent.game_id = h->games[game].id;
    m->depth = 0;
    m->input[0] = 0;
    m->pairing_code[0] = 0;
    page(m, SL_CONNECTING);
    emit(m, SL_CMD_STREAM);
}
static void start(sl_ui_model *m, int game, bool test_only) {
    start_id(m, game, 0, test_only);
}
/* A en una tarjeta: jugar si está instalado; si no, pedir la instalación en la PC
 * y abrir Big Picture para ver el asistente de Steam. */
static void caldera_wake(sl_ui_model *m, uint32_t appid) {
    m->caldera_waking = true;
    m->caldera_wake_appid = appid;
    m->caldera_wake_at = m->caldera_wake_sent_at = m->now;
    m->caldera_request = SL_CALDERA_REQ_WAKE;
    m->caldera_request_appid = 0;
    caldera_notice(m, "Despertando la PC…");
}
static void caldera_play(sl_ui_model *m) {
    const sl_caldera_game *g = sl_ui_caldera_selected(m);
    if (!g)
        return;
    if (!sl_ui_caldera_online(m) || sl_ui_caldera_preparing(m)) {
        caldera_wake(m, g->appid);
        return;
    }
    if (g->installed) {
        start_id(m, -1, g->appid, false);
        return;
    }
    m->caldera_request = SL_CALDERA_REQ_INSTALL;
    m->caldera_request_appid = g->appid;
    start_id(m, -1, 0, false);
}
static void move(sl_ui_model *m, sl_action direction) {
    const sl_control *from = NULL;
    for (int i = 0; i < m->layout.count; ++i)
        if (m->layout.controls[i].id == m->focus)
            from = &m->layout.controls[i];
    if (!from)
        return;
    int best = 0, score = 2147483647, fx = from->x + from->w / 2, fy = from->y + from->h / 2;
    for (int i = 0; i < m->layout.count; ++i) {
        const sl_control *c = &m->layout.controls[i];
        if (c->disabled)
            continue;
        int dx = c->x + c->w / 2 - fx, dy = c->y + c->h / 2 - fy;
        int along = (direction == SL_LEFT    ? -dx
                     : direction == SL_RIGHT ? dx
                     : direction == SL_UP    ? -dy
                                             : dy);
        int across = (direction == SL_LEFT || direction == SL_RIGHT) ? abs(dy) : abs(dx);
        if (along > 0 && along + across * 4 < score) {
            best = c->id;
            score = along + across * 4;
        }
    }
    if (best)
        m->focus = best;
}

/* ---------------- Ajustes de Caldera ---------------- */
typedef struct cfg_perfil {
    const char *name, *detail;
    uint32_t quality, bitrate;
    bool fec;
    uint32_t resolution;
} cfg_perfil;
static const cfg_perfil CFG_PERFILES[4] = {
    {"Automático", "Recomendado: Steam mide tu WiFi y ajusta solo la calidad.", 0, UINT32_MAX, true, 0},
    {"Máxima nitidez", "Para la tele con buen WiFi: más bitrate y la mejor imagen.", 2, 30000, false, 0},
    {"Menos retraso", "Para juegos de reflejos: respuesta rápida, a 720p.", 1, 15000, false, 1},
    {"Red mala", "Lejos del router: poco bitrate y corrección de errores.", 1, 6000, true, 1},
};
static const uint32_t CFG_BITRATES[8] = {UINT32_MAX, 6000, 10000, 15000, 20000, 30000, 50000, 0};
static const uint32_t CFG_GRACIAS[5] = {15, 30, 45, 90, 180};
static const uint32_t CFG_PANTALLAS[3][2] = {{1280, 720}, {1600, 900}, {1920, 1080}};

static int cfg_perfil_actual(const sl_ui_model *m) {
    for (int i = 0; i < 4; ++i)
        if (CFG_PERFILES[i].quality == m->store.quality &&
            CFG_PERFILES[i].bitrate == m->store.bitrate_kbps &&
            CFG_PERFILES[i].fec == m->store.unreliable_fec &&
            CFG_PERFILES[i].resolution == (uint32_t)m->resolution)
            return i;
    return -1;
}
static bool cfg_pc(const sl_ui_model *m) {
    return m->caldera_cfg_pc.valid && sl_ui_caldera_online(m);
}
int sl_ui_caldera_cfg_rows(const sl_ui_model *m, int *rows, int capacity) {
    int n = 0;
#define ADD(r)                                                                                     \
    do {                                                                                           \
        if (n < capacity)                                                                          \
            rows[n++] = (r);                                                                       \
    } while (0)
    ADD(SL_CFG_PERFIL);
    ADD(SL_CFG_FPS);
    ADD(SL_CFG_CERRAR);
    ADD(SL_CFG_PANTALLA);
    if (m->caldera_cfg_pc.wowlan >= 0 || !m->caldera_cfg_pc.valid)
        ADD(SL_CFG_DESPERTAR);
    ADD(SL_CFG_FINOS);
    if (m->caldera_cfg_fine) {
        ADD(SL_CFG_CALIDAD);
        ADD(SL_CFG_BITRATE);
        ADD(SL_CFG_RES);
        ADD(SL_CFG_FEC);
        ADD(SL_CFG_HZ);
    }
    if (m->caldera_cfg_screen)
        ADD(SL_CFG_REINICIAR);
    ADD(SL_CFG_NSL);
#undef ADD
    return n;
}
void sl_ui_caldera_cfg_row(const sl_ui_model *m, int row, const char **label, char *value,
                           size_t size, const char **detail, int *kind, bool *enabled, bool *on) {
    const sl_caldera_config *pc = &m->caldera_cfg_pc;
    bool have_pc = cfg_pc(m);
    *kind = 0;
    *enabled = true;
    *on = false;
    *detail = "";
    value[0] = 0;
    switch ((sl_caldera_cfg_row)row) {
    case SL_CFG_PERFIL: {
        int p = cfg_perfil_actual(m);
        *label = "Transmisión";
        snprintf(value, size, "%s", p >= 0 ? CFG_PERFILES[p].name : "Personalizado");
        *detail = p >= 0 ? CFG_PERFILES[p].detail
                         : "Cambiaste los ajustes finos. Elegí un perfil para volver a uno listo.";
        break;
    }
    case SL_CFG_FPS:
        *label = "Contador de FPS";
        *kind = 1;
        *on = pc->fps;
        *enabled = have_pc;
        *detail = "Se ve dentro del juego. Durante la partida: − y + juntos, rápido.";
        break;
    case SL_CFG_CERRAR:
        *label = "Cerrar el juego al salir";
        if (!pc->close)
            snprintf(value, size, "Nunca");
        else if (pc->grace >= 120)
            snprintf(value, size, "A los %u min", (unsigned)(pc->grace / 60));
        else
            snprintf(value, size, "A los %u s", (unsigned)pc->grace);
        *enabled = have_pc;
        *detail = "Si la Switch se desconecta y no vuelve en ese tiempo, se cierra el juego en la PC.";
        break;
    case SL_CFG_PANTALLA:
        *label = "Pantalla de la PC";
        snprintf(value, size, "%up", (unsigned)pc->height);
        *enabled = have_pc;
        *detail = "La pantalla virtual donde corre el juego. 1080p luce mejor en la tele pero exige más.";
        break;
    case SL_CFG_DESPERTAR:
        *label = "Despertar la PC desde aquí";
        *kind = 1;
        *on = pc->wowlan == 1;
        *enabled = have_pc && pc->wowlan >= 0;
        *detail = "Con la PC suspendida, al elegir un juego la Switch la despierta por WiFi.";
        break;
    case SL_CFG_FINOS:
        *label = m->caldera_cfg_fine ? "Ocultar ajustes finos" : "Ajustes finos";
        *kind = 2;
        *detail = "Calidad, bitrate, resolución, corrección de errores y cuadros de la PC.";
        break;
    case SL_CFG_CALIDAD:
        *label = "Calidad";
        snprintf(value, size, "%s",
                 m->store.quality == 1 ? "Rápida" : m->store.quality == 2 ? "Nítida" : "Equilibrada");
        *detail = "Rápida da menos retraso; Nítida, mejor imagen.";
        break;
    case SL_CFG_BITRATE:
        *label = "Bitrate máximo";
        if (m->store.bitrate_kbps == UINT32_MAX)
            snprintf(value, size, "Automático");
        else if (!m->store.bitrate_kbps)
            snprintf(value, size, "Sin límite");
        else
            snprintf(value, size, "%u Mbps", (unsigned)(m->store.bitrate_kbps / 1000));
        *detail = "Automático deja que Steam lo ajuste según tu WiFi.";
        break;
    case SL_CFG_RES:
        *label = "Resolución del video";
        snprintf(value, size, "%s",
                 m->resolution == SL_RESOLUTION_720    ? "720p"
                 : m->resolution == SL_RESOLUTION_1080 ? "1080p"
                                                       : "Automática");
        *detail = "Automática: 720p en portátil y 1080p en el dock.";
        break;
    case SL_CFG_FEC:
        *label = "Corrección de errores";
        *kind = 1;
        *on = m->store.unreliable_fec;
        *detail = "Ayuda si el WiFi pierde paquetes (cuadros rotos). Usa un poco más de red.";
        break;
    case SL_CFG_HZ:
        *label = "Cuadros de la PC";
        snprintf(value, size, "%u por segundo", (unsigned)(pc->hz ? pc->hz : 60));
        *enabled = have_pc;
        *detail = "30 cuida el calor y la batería de la laptop; 60 es más fluido.";
        break;
    case SL_CFG_REINICIAR:
        *label = "Aplicar la pantalla ahora";
        *kind = 2;
        *enabled = have_pc;
        *detail = "Reinicia Steam en la PC (tarda unos 30 s). Cierra el juego si hay uno abierto.";
        break;
    case SL_CFG_NSL:
        *label = "Más ajustes";
        *kind = 2;
        *detail = "Idioma, sonido, emparejar PCs y el resto de ajustes de la app.";
        break;
    }
}
static void cfg_send(sl_ui_model *m, const char *arg) {
    m->caldera_request = SL_CALDERA_REQ_CONFIG;
    m->caldera_request_appid = 0;
    snprintf(m->caldera_request_arg, sizeof(m->caldera_request_arg), "%s", arg);
    m->caldera_cfg_sent_at = m->now;
}
static void cfg_stream_changed(sl_ui_model *m) {
    if (m->command.type == SL_CMD_NONE)
        emit(m, SL_CMD_SAVE);
    int p = cfg_perfil_actual(m);
    static const char *ids[4] = {"auto", "nitido", "rapido", "red_mala"};
    char arg[96];
    snprintf(arg, sizeof(arg), "calidad=%u&bitrate=%d&fec=%d&resolucion=%u&perfil=%s",
             (unsigned)m->store.quality, (int)(int32_t)m->store.bitrate_kbps,
             m->store.unreliable_fec ? 1 : 0, (unsigned)m->resolution, p >= 0 ? ids[p] : "personal");
    if (sl_ui_caldera_online(m))
        cfg_send(m, arg);
}
static int cycle(int value, int count, int step) {
    return ((value + step) % count + count) % count;
}
static void cfg_change(sl_ui_model *m, int row, int step) {
    sl_caldera_config *pc = &m->caldera_cfg_pc;
    bool have_pc = cfg_pc(m);
    char arg[96];
    switch ((sl_caldera_cfg_row)row) {
    case SL_CFG_PERFIL: {
        int p = cfg_perfil_actual(m);
        p = p < 0 ? 0 : cycle(p, 4, step);
        m->store.quality = CFG_PERFILES[p].quality;
        m->store.bitrate_kbps = CFG_PERFILES[p].bitrate;
        m->store.unreliable_fec = CFG_PERFILES[p].fec;
        m->resolution = (sl_resolution)CFG_PERFILES[p].resolution;
        cfg_stream_changed(m);
        break;
    }
    case SL_CFG_FPS:
        if (!have_pc)
            break;
        pc->fps = !pc->fps;
        snprintf(arg, sizeof(arg), "fps=%d", pc->fps ? 1 : 0);
        cfg_send(m, arg);
        break;
    case SL_CFG_CERRAR: {
        if (!have_pc)
            break;
        int i = 0; /* 0 = nunca */
        if (pc->close)
            for (int k = 0; k < 5; ++k)
                if (pc->grace >= CFG_GRACIAS[k])
                    i = k + 1;
        i = cycle(i, 6, step);
        pc->close = i > 0;
        if (i > 0)
            pc->grace = CFG_GRACIAS[i - 1];
        snprintf(arg, sizeof(arg), i ? "cerrar=1&gracia=%u" : "cerrar=0", (unsigned)pc->grace);
        cfg_send(m, arg);
        break;
    }
    case SL_CFG_PANTALLA: {
        if (!have_pc)
            break;
        int i = 0;
        for (int k = 0; k < 3; ++k)
            if (pc->height == CFG_PANTALLAS[k][1])
                i = k;
        i = cycle(i, 3, step);
        pc->width = CFG_PANTALLAS[i][0];
        pc->height = CFG_PANTALLAS[i][1];
        snprintf(arg, sizeof(arg), "ancho=%u&alto=%u", (unsigned)pc->width, (unsigned)pc->height);
        cfg_send(m, arg);
        m->caldera_cfg_screen = true;
        break;
    }
    case SL_CFG_HZ:
        if (!have_pc)
            break;
        pc->hz = pc->hz == 30 ? 60 : 30;
        snprintf(arg, sizeof(arg), "hz=%u", (unsigned)pc->hz);
        cfg_send(m, arg);
        m->caldera_cfg_screen = true;
        break;
    case SL_CFG_DESPERTAR:
        if (!have_pc || pc->wowlan < 0)
            break;
        pc->wowlan = pc->wowlan == 1 ? 0 : 1;
        snprintf(arg, sizeof(arg), "wowlan=%d", pc->wowlan);
        cfg_send(m, arg);
        break;
    case SL_CFG_CALIDAD:
        m->store.quality = (uint32_t)cycle((int)m->store.quality, 3, step);
        cfg_stream_changed(m);
        break;
    case SL_CFG_BITRATE: {
        int i = 0;
        for (int k = 0; k < 8; ++k)
            if (CFG_BITRATES[k] == m->store.bitrate_kbps)
                i = k;
        m->store.bitrate_kbps = CFG_BITRATES[cycle(i, 8, step)];
        cfg_stream_changed(m);
        break;
    }
    case SL_CFG_RES:
        m->resolution = (sl_resolution)cycle((int)m->resolution, 3, step);
        cfg_stream_changed(m);
        break;
    case SL_CFG_FEC:
        m->store.unreliable_fec = !m->store.unreliable_fec;
        cfg_stream_changed(m);
        break;
    default:
        break;
    }
}
static void cfg_open(sl_ui_model *m) {
    m->caldera_cfg = true;
    m->caldera_cfg_sel = 0;
    m->caldera_cfg_at = m->now;
    if (m->caldera)
        m->caldera_cfg_pc = m->caldera->config;
}
static void cfg_close(sl_ui_model *m) {
    m->caldera_cfg = false;
    m->caldera_cfg_at = m->now;
}
static void cfg_action(sl_ui_model *m, sl_action a) {
    int rows[16];
    int n = sl_ui_caldera_cfg_rows(m, rows, 16);
    if (m->caldera_cfg_sel >= n)
        m->caldera_cfg_sel = n - 1;
    int row = rows[m->caldera_cfg_sel];
    switch (a) {
    case SL_UP:
        if (m->caldera_cfg_sel > 0)
            --m->caldera_cfg_sel;
        break;
    case SL_DOWN:
        if (m->caldera_cfg_sel + 1 < n)
            ++m->caldera_cfg_sel;
        break;
    case SL_LEFT:
    case SL_RIGHT:
        cfg_change(m, row, a == SL_LEFT ? -1 : 1);
        break;
    case SL_ACCEPT:
        if (row == SL_CFG_FINOS)
            m->caldera_cfg_fine = !m->caldera_cfg_fine;
        else if (row == SL_CFG_REINICIAR) {
            if (cfg_pc(m)) {
                m->caldera_request = SL_CALDERA_REQ_RESTART;
                m->caldera_cfg_screen = false;
                cfg_close(m);
                caldera_notice(m, "Reiniciando Steam en la PC… (unos 30 s)");
            }
        } else if (row == SL_CFG_NSL) {
            cfg_close(m);
            push(m, SL_SETTINGS);
        } else
            cfg_change(m, row, 1);
        break;
    case SL_BACK:
    case SL_OPEN_SETTINGS:
        cfg_close(m);
        break;
    default:
        break;
    }
}

/* ---------------- Elegir PC ---------------- */
int sl_ui_caldera_pcs_first(const sl_ui_model *m) {
    int total = m->store.registry.count + 1; /* + "Agregar otra PC" */
    int first = m->caldera_pcs_sel - (SL_CALDERA_PCS_SHOWN - 2);
    if (first > total - SL_CALDERA_PCS_SHOWN)
        first = total - SL_CALDERA_PCS_SHOWN;
    return first < 0 ? 0 : first;
}
static void pcs_show(sl_ui_model *m, bool open) {
    m->caldera_pcs = open;
    m->caldera_pcs_at = m->now;
    m->caldera_pcs_sel = sl_ui_adding_host(m) ? m->store.registry.count : m->store.registry.selected;
}
static void pcs_select(sl_ui_model *m, int index) {
    m->adding_host = false;
    m->store.registry.selected = index;
    m->focus = m->store.registry.hosts[index].focus;
    m->caldera_sel = 0;
    m->caldera_pos = m->caldera_scroll = m->caldera_target = 0;
    m->caldera_sel_at = m->now;
    m->caldera_waking = false;
    m->caldera_wait_host = 0;
}
static void pcs_connect(sl_ui_model *m, int index) {
    if (index < 0 || index > m->store.registry.count)
        return;
    if (index == m->store.registry.count) {
        pcs_show(m, false);
        sl_ui_action(m, SL_OPEN_ADD, 0);
        return;
    }
    const sl_host *h = &m->store.registry.hosts[index];
    bool online = sl_host_online(h, m->now);
    if (!h->paired && !online) {
        caldera_notice(m, "Esa PC no responde: encendela y abrí Steam");
        return;
    }
    m->caldera_picked = true;
    if (sl_ui_adding_host(m) || index != m->store.registry.selected)
        pcs_select(m, index);
    pcs_show(m, false);
    if (!h->paired)
        start(m, -1, false); /* Muestra el código y vuelve a la biblioteca. */
}
static void pcs_action(sl_ui_model *m, sl_action a, int arg) {
    int last = m->store.registry.count;
    if (m->caldera_pcs_sel > last)
        m->caldera_pcs_sel = last;
    switch (a) {
    case SL_UP:
        if (m->caldera_pcs_sel > 0)
            --m->caldera_pcs_sel;
        break;
    case SL_DOWN:
        if (m->caldera_pcs_sel < last)
            ++m->caldera_pcs_sel;
        break;
    case SL_ACCEPT:
        pcs_connect(m, m->caldera_pcs_sel);
        break;
    case SL_CALDERA_PC:
        pcs_connect(m, arg);
        break;
    case SL_BACK:
    case SL_CALDERA_PCS:
        pcs_show(m, false);
        break;
    default:
        break;
    }
    sl_ui_layout(m);
}
void sl_ui_caldera_linked(sl_ui_model *m) {
    m->caldera_linking = false;
    m->caldera_linked = true;
    ++m->generation;
    emit(m, SL_CMD_CANCEL);
    m->depth = 0;
    page(m, SL_STOPPING);
}
static void caldera_pc_tick(sl_ui_model *m) {
    if (!m->caldera_on)
        return;
    if (m->page != SL_HOME) {
        m->caldera_pcs = false;
        m->caldera_wait_host = 0; /* Al volver se espera de nuevo. */
        return;
    }
    if (m->caldera_linked && m->command.type == SL_CMD_NONE) {
        m->caldera_linked = false;
        emit(m, SL_CMD_SAVE);
        caldera_notice(m, "PC vinculada");
    }
    if (sl_ui_adding_host(m))
        return;
    sl_host_registry *r = &m->store.registry;
    /* Al abrir: si la última PC está apagada y hay otra vinculada encendida (Windows y
     * Linux en la misma máquina), esa. En cuanto se elige una a mano, no se cambia más. */
    if (!m->caldera_picked && !m->caldera_pcs && !m->caldera_cfg && !m->caldera_waking &&
        m->now - m->caldera_started < 30000 && m->now - m->caldera_started > 2500 &&
        !sl_host_online(&r->hosts[r->selected], m->now))
        for (int i = 0; i < r->count; ++i)
            if (r->hosts[i].paired && sl_host_online(&r->hosts[i], m->now)) {
                char text[96];
                pcs_select(m, i);
                m->caldera_picked = true;
                snprintf(text, sizeof(text), "Conectado a %.60s", r->hosts[i].name);
                caldera_notice(m, text);
                break;
            }
    const sl_host *h = &r->hosts[r->selected];
    if (!h->paired || !sl_host_online(h, m->now) || sl_ui_caldera(m))
        m->caldera_wait_host = 0;
    else if (m->caldera_wait_host != h->id) {
        m->caldera_wait_host = h->id;
        m->caldera_wait_at = m->now;
    }
}
static void action(sl_ui_model *m, sl_action a, int arg) {
    if (m->page == SL_CLOSING || m->leaving)
        return;
    if (m->caldera_pcs && m->page == SL_HOME) {
        pcs_action(m, a, arg);
        return;
    }
    if (a == SL_CALDERA_PCS) {
        if (m->caldera_on && m->page == SL_HOME && !m->caldera_cfg) {
            pcs_show(m, true);
            sl_ui_layout(m);
        }
        return;
    }
    if (m->page == SL_HOME && (a == SL_ACCEPT || a == SL_RECENT || a == SL_CALDERA_PLAY ||
                               a == SL_CALDERA_GAME || (a >= SL_LEFT && a <= SL_DOWN)))
        m->caldera_picked = true; /* Ya está usando esta PC. */
    if ((a == SL_ACCEPT || a == SL_RECENT) && sl_ui_caldera_waiting(m))
        return; /* La biblioteca está por llegar; Y abre Big Picture igual. */
    if (m->caldera_cfg) {
        if (sl_ui_caldera(m)) {
            cfg_action(m, a);
            return;
        }
        m->caldera_cfg = false;
    }
    if (a >= SL_LEFT && a <= SL_DOWN) {
        if (m->layout.compact || m->page == SL_SHORTCUT || m->page == SL_UPDATE ||
            m->page == SL_UPDATE_RESULT || m->page == SL_CONNECTING || m->page == SL_SAVING ||
            m->page == SL_PAIRING || m->page == SL_NETWORK_TEST)
            return;
        if (sl_ui_caldera(m)) {
            if (a == SL_LEFT || a == SL_RIGHT) {
                if (m->focus < SL_CALDERA_CARD_ID)
                    m->focus = SL_CALDERA_CARD_ID + m->caldera_sel;
                else
                    caldera_select(m, m->caldera_sel + (a == SL_LEFT ? -1 : 1));
            } else if (m->caldera_tab == 1) {
                int next = m->caldera_sel + (a == SL_UP ? -SL_CALDERA_GRID_COLS : SL_CALDERA_GRID_COLS);
                if (next >= 0 && next < caldera_count(m))
                    caldera_select(m, next);
                else if (a == SL_DOWN && m->caldera_sel / SL_CALDERA_GRID_COLS <
                                             (caldera_count(m) - 1) / SL_CALDERA_GRID_COLS)
                    caldera_select(m, caldera_count(m) - 1);
                m->focus = SL_CALDERA_CARD_ID + m->caldera_sel;
            } else if (a == SL_UP)
                m->focus = 60;
            else
                m->focus = SL_CALDERA_CARD_ID + m->caldera_sel;
            sl_ui_layout(m);
            return;
        }
        if (m->page == SL_HOME && !sl_ui_adding_host(m)) {
            int count = sl_ui_game_count(m);
            if (count && !m->games_dragging && (a == SL_LEFT || a == SL_RIGHT)) {
                int index = m->focus >= 40 && m->focus < 40 + count ? m->focus - 40 : 0;
                index += a == SL_LEFT ? -1 : 1;
                if (index < 0)
                    index = 0;
                if (index >= count)
                    index = count - 1;
                m->focus = 40 + index;
                show_game(m, index);
                sl_ui_layout(m);
            }
        } else
            move(m, a);
        return;
    }
    if (a == SL_ACCEPT) {
        /* A must not activate the only B-labelled control on a wait screen. */
        if (m->page == SL_CONNECTING || m->page == SL_SAVING || m->page == SL_PAIRING ||
            m->page == SL_NETWORK_TEST)
            return;
        if (sl_ui_caldera(m)) {
            if (m->focus >= SL_CALDERA_CARD_ID || m->focus == 60)
                caldera_play(m);
            else
                sl_ui_activate(m, m->focus);
            return;
        }
        sl_host *home_host = selected(m);
        if (m->page == SL_HOME && !sl_ui_adding_host(m) &&
            (!sl_ui_game_count(m) || (home_host && !home_host->paired))) {
            sl_ui_action(m, SL_START, 0);
            return;
        }
        if (m->layout.compact || m->page == SL_SHORTCUT || m->page == SL_UPDATE ||
            m->page == SL_UPDATE_RESULT) {
            /* Confirm dialogs advertise fixed A/B actions, not focus navigation. */
            for (int i = 0; i < m->layout.count; ++i)
                if (m->layout.controls[i].primary) {
                    sl_ui_activate(m, m->layout.controls[i].id);
                    break;
                }
            return;
        }
        sl_ui_activate(m, m->focus);
        return;
    }
    sl_host *h = selected(m);
    switch (a) {
    case SL_CALDERA_TAB:
        if (!sl_ui_caldera(m) || arg < 0 || arg > 1)
            break;
        if (m->caldera_tab != arg) {
            m->caldera_tab = arg;
            m->caldera_sel = 0;
            m->caldera_target = m->caldera_scroll = 0;
            m->caldera_pos = 0;
            m->caldera_sel_at = m->now;
        }
        m->focus = SL_CALDERA_CARD_ID;
        break;
    case SL_CALDERA_GAME:
        if (!sl_ui_caldera(m))
            break;
        if (arg == m->caldera_sel && m->focus == SL_CALDERA_CARD_ID + arg)
            caldera_play(m);
        else
            caldera_select(m, arg);
        break;
    case SL_CALDERA_PLAY:
        if (sl_ui_caldera(m))
            caldera_play(m);
        break;
    case SL_CALDERA_FPS:
        if (m->streaming && m->page == SL_MENU) {
            m->caldera_request = SL_CALDERA_REQ_FPS; /* El menú muestra el estado nuevo. */
            m->caldera_request_appid = 0;
        }
        break;
    case SL_CALDERA_GO: {
        static const char *const where[] = {"inicio", "descargas", "ajustes"};
        if (m->streaming && m->page == SL_MENU && arg >= 0 && arg < 3) {
            m->caldera_request = SL_CALDERA_REQ_GO;
            m->caldera_request_appid = 0;
            snprintf(m->caldera_request_arg, sizeof(m->caldera_request_arg), "%s", where[arg]);
            back(m);
        }
        break;
    }
    case SL_CALDERA_SUSPEND:
        if (!sl_ui_caldera(m))
            break;
        m->caldera_request = SL_CALDERA_REQ_SUSPEND;
        m->caldera_request_appid = 0;
        m->caldera_waking = false;
        caldera_notice(m, "Suspendiendo la PC…");
        break;
    case SL_PREV_HOST:
    case SL_NEXT_HOST:
        if (sl_ui_caldera(m)) {
            sl_ui_action(m, SL_CALDERA_TAB, a == SL_PREV_HOST ? 0 : 1);
            return;
        }
        /* fallthrough */
    case SL_SELECT_HOST:
        if (m->page != SL_HOME)
            break;
        if (h)
            h->focus = m->focus;
        else
            m->add_focus = m->focus;
        int target = sl_ui_adding_host(m) ? m->store.registry.count : m->store.registry.selected;
        if (a == SL_SELECT_HOST) {
            if (arg < 0 || arg > m->store.registry.count)
                break;
            target = arg;
        } else
            target = (target + (a == SL_PREV_HOST ? -1 : 1) + m->store.registry.count + 1) %
                     (m->store.registry.count + 1);
        m->adding_host = target == m->store.registry.count;
        if (!m->adding_host)
            m->store.registry.selected = target;
        m->focus = m->adding_host ? m->add_focus : selected(m)->focus;
        break;
    case SL_START:
        if (sl_ui_caldera(m) && (!sl_ui_caldera_online(m) || sl_ui_caldera_preparing(m)))
            caldera_wake(m, UINT32_MAX);
        else if (m->page == SL_HOME)
            start(m, -1, false);
        break;
    case SL_RECENT:
        if (m->page == SL_HOME && h && h->paired && sl_host_online(h, m->now) && arg >= 0 &&
            arg < sl_ui_game_count(m))
            start(m, arg, false);
        break;
    case SL_RUN_NETWORK_TEST:
        if (m->page == SL_NETWORK_SETTINGS && !m->streaming)
            start(m, -1, true);
        break;
    case SL_TEST_DECIDE:
        if (m->page == SL_NETWORK_RESULT) {
            emit(m, SL_CMD_TEST_CONFIRM);
            m->command.accept_recommendation = arg != 0;
            page(m, m->intent.test_only ? SL_STOPPING : SL_CONNECTING);
        }
        break;
    case SL_OPEN_SETTINGS:
        if (sl_ui_caldera(m))
            cfg_open(m);
        else if (m->page == SL_HOME && !m->streaming)
            push(m, SL_SETTINGS);
        break;
    case SL_OPEN_SHORTCUT:
        if (m->page == SL_APP_SETTINGS && !m->streaming)
            push(m, SL_SHORTCUT);
        break;
    case SL_CONFIRM_SHORTCUT:
        if (m->page == SL_SHORTCUT && !m->streaming) {
            ++m->generation;
            page(m, SL_INSTALLING);
            emit(m, SL_CMD_SHORTCUT);
        }
        break;
    case SL_OPEN_AV_SETTINGS:
    case SL_OPEN_NETWORK_SETTINGS:
    case SL_OPEN_HOST_SETTINGS:
    case SL_OPEN_APP_SETTINGS:
        if (m->page == SL_SETTINGS && !m->streaming)
            push(m, a == SL_OPEN_AV_SETTINGS        ? SL_AV_SETTINGS
                    : a == SL_OPEN_NETWORK_SETTINGS ? SL_NETWORK_SETTINGS
                    : a == SL_OPEN_HOST_SETTINGS    ? SL_HOST_SETTINGS
                                                    : SL_APP_SETTINGS);
        break;
    case SL_OPEN_ADD:
        if (!m->streaming &&
            (m->page == SL_SETTINGS || m->page == SL_HOST_SETTINGS || m->page == SL_HOME)) {
            m->adding_host = true;
            m->depth = 0;
            page(m, SL_HOME);
            m->focus = m->add_focus;
        }
        break;
    case SL_OPEN_REMOTE_PAIR:
        if (m->cloud_ready && !m->streaming && m->page == SL_HOME && sl_ui_adding_host(m)) {
            ++m->generation;
            m->intent = (sl_command){.type = SL_CMD_REMOTE_PAIR, .generation = m->generation};
            m->depth = 0;
            m->pairing_code[0] = 0;
            m->had_stream = false;
            page(m, SL_PAIRING);
            emit(m, SL_CMD_REMOTE_PAIR);
        }
        break;
    case SL_OPEN_MANUAL:
        if (!m->streaming && m->page == SL_HOME && sl_ui_adding_host(m)) {
            m->input[0] = 0;
            push(m, SL_MANUAL);
        }
        break;
    case SL_OPEN_LANGUAGE:
        if (m->page == SL_APP_SETTINGS && !m->streaming) {
            push(m, SL_LANGUAGE);
            m->focus = 100 + sl_i18n_language();
        }
        break;
    case SL_SET_LANGUAGE:
        if (m->page == SL_LANGUAGE && arg >= 0 && arg < SL_LANG_COUNT) {
            sl_i18n_set(arg);
            emit(m, SL_CMD_SAVE);
        }
        break;
    case SL_OPEN_BANDWIDTH: {
        if (m->page != SL_NETWORK_SETTINGS || m->streaming)
            break;
        push(m, SL_BANDWIDTH);
        const uint32_t rates[] = {4000, 6000, 10000, 20000};
        m->focus = sl_bitrate_valid(m->store.bitrate_kbps) ? 101 : 9;
        for (int i = 0; i < 4; ++i)
            if (m->store.bitrate_kbps == rates[i])
                m->focus = 100 + i;
        if (m->store.bitrate_kbps == UINT32_MAX)
            m->focus = 104;
        else if (m->store.bitrate_kbps == 0)
            m->focus = 105;
        break;
    }
    case SL_OPEN_QUALITY:
        if (m->page != SL_AV_SETTINGS || m->streaming)
            break;
        push(m, SL_QUALITY);
        m->focus = 100 + (m->store.quality <= 2 ? (int)m->store.quality : 0);
        break;
    case SL_OPEN_RESOLUTION:
        if (m->page == SL_AV_SETTINGS && !m->streaming) {
            push(m, SL_RESOLUTION);
            m->focus = m->resolution == SL_RESOLUTION_1080  ? 102
                       : m->resolution == SL_RESOLUTION_720 ? 101
                                                            : 100;
        }
        break;
    case SL_OPEN_FORGET:
        if (h && m->page == SL_HOST_SETTINGS && !m->streaming)
            push(m, SL_FORGET);
        break;
    case SL_CONFIRM_FORGET:
        if (m->page == SL_FORGET && h) {
            sl_host removed = *h;
            sl_host_forget(&m->store.registry, h->id);
            m->depth = 0;
            page(m, SL_HOME);
            /* The runtime owns the key files. Removing the list entry alone
             * leaves the old per-host secret usable and makes a rediscovered
             * host look unpaired while it still authorizes without a PIN. */
            m->command = (sl_command){.type = SL_CMD_FORGET,
                                      .generation = m->generation,
                                      .host = removed};
        }
        break;
    case SL_OPEN_MENU:
        if (sl_ui_remote(m)) {
            m->depth = 0;
            push(m, SL_MENU);
        }
        break;
    case SL_DEBUG:
#if NSL_DIAGNOSTICS
        if (m->streaming && m->page == SL_MENU) {
            m->debug = !m->debug;
            back(m);
        }
#endif
        break;
    case SL_OPEN_END_GAME:
        if (m->streaming)
            push(m, SL_END_GAME);
        break;
    case SL_CONFIRM_END_GAME:
        if (m->streaming && m->page == SL_END_GAME) {
            ++m->generation;
            page(m, SL_STOPPING);
            m->ending_game = true;
            emit(m, SL_CMD_END_GAME);
        }
        break;
    case SL_OPEN_DISCONNECT:
        if (m->streaming)
            push(m, SL_DISCONNECT);
        break;
    case SL_CONFIRM_STOP:
        if (m->page == SL_DISCONNECT) {
            ++m->generation;
            page(m, SL_STOPPING);
            emit(m, SL_CMD_STOP);
        }
        break;
    case SL_OPEN_GUIDE_KEY:
        if (m->page == SL_APP_SETTINGS && !m->streaming) {
            push(m, SL_GUIDE_KEY);
            m->focus = m->guide_key == SL_GUIDE_KEY_CAPTURE ? 101 : 100;
        }
        break;
    case SL_SET_GUIDE_KEY:
        if (m->page == SL_GUIDE_KEY && !m->streaming &&
            sl_guide_key_valid((sl_guide_key)arg)) {
            m->guide_key = (sl_guide_key)arg;
            emit(m, SL_CMD_SAVE);
            back(m);
        }
        break;
    case SL_UPDATE_CHECK:
        if (m->page == SL_APP_SETTINGS && !m->streaming) {
            m->update_check = !m->update_check;
            emit(m, SL_CMD_SAVE);
        }
        break;
    case SL_CONFIRM_UPDATE:
        if ((m->page == SL_UPDATE || (m->page == SL_UPDATE_RESULT && !m->update_succeeded)) &&
            !m->streaming) {
            if (m->page == SL_UPDATE && m->skip_update) {
                emit(m, SL_CMD_IGNORE_UPDATE);
                snprintf(m->command.text, sizeof(m->command.text), "%s", m->update_version);
                break;
            }
            page(m, SL_UPDATING);
            emit(m, SL_CMD_UPDATE);
        }
        break;
    case SL_SKIP_UPDATE:
        if (m->page == SL_UPDATE && !m->streaming) {
            m->skip_update = !m->skip_update;
            m->focus = 103;
        }
        break;
    case SL_FINISH_UPDATE:
    case SL_CONFIRM_EXIT:
        if (m->page == SL_EXIT ||
            (a == SL_FINISH_UPDATE && m->page == SL_UPDATE_RESULT && m->update_succeeded)) {
            ++m->generation;
            m->closing = true;
            page(m, SL_CLOSING);
            emit(m, SL_CMD_EXIT);
        }
        break;
    case SL_BACK:
        if (m->page == SL_NETWORK_RESULT) {
            emit(m, SL_CMD_TEST_CONFIRM);
            m->command.accept_recommendation = false;
            page(m, m->intent.test_only ? SL_STOPPING : SL_CONNECTING);
        } else if (m->page == SL_HOME) {
            if (sl_ui_adding_host(m) && m->store.registry.count) {
                m->adding_host = false;
                m->focus = selected(m)->focus;
            } else
                push(m, SL_EXIT);
        } else if (m->page == SL_PAIRING || m->page == SL_SAVING || m->page == SL_CONNECTING ||
                   m->page == SL_PIN || m->page == SL_ERROR || m->page == SL_NETWORK_TEST ||
                   (m->page == SL_STOPPING && m->ending_game)) {
            ++m->generation;
            emit(m, SL_CMD_CANCEL);
            m->depth = 0;
            page(m, SL_STOPPING);
        } else if (m->page != SL_STREAM && m->page != SL_STOPPING && m->page != SL_INSTALLING &&
                   m->page != SL_UPDATING)
            back(m);
        break;
    case SL_DIGIT:
        if (m->page == SL_PIN || m->page == SL_MANUAL) {
            size_t n = strlen(m->input), limit = m->page == SL_PIN ? 15 : 15;
            if (n < limit && ((arg >= '0' && arg <= '9') || (m->page == SL_MANUAL && arg == '.'))) {
                m->input[n] = (char)arg;
                m->input[n + 1] = 0;
            }
        }
        break;
    case SL_ERASE:
        if ((m->page == SL_PIN || m->page == SL_MANUAL) && m->input[0])
            m->input[strlen(m->input) - 1] = 0;
        break;
    case SL_SUBMIT:
        if (!m->input[0])
            break;
        if (m->page == SL_PIN) {
            snprintf(m->intent.text, sizeof(m->intent.text), "%s", m->input);
            page(m, SL_CONNECTING);
            emit(m, SL_CMD_STREAM);
            m->command.security_pin_retry = true;
        } else if (m->page == SL_MANUAL) {
            ++m->generation;
            memset(&m->intent, 0, sizeof(m->intent));
            snprintf(m->intent.text, sizeof(m->intent.text), "%s", m->input);
            page(m, SL_CONNECTING);
            emit(m, SL_CMD_MANUAL);
        }
        break;
    case SL_SET_BANDWIDTH:
        if (m->page == SL_BANDWIDTH && sl_bitrate_valid((uint32_t)arg)) {
            m->store.bitrate_kbps = (uint32_t)arg;
            emit(m, SL_CMD_SAVE);
            back(m);
        }
        break;
    case SL_SET_QUALITY:
        if (m->page == SL_QUALITY && arg >= 0 && arg <= 2) {
            m->store.quality = (uint32_t)arg;
            emit(m, SL_CMD_SAVE);
            back(m);
        }
        break;
    case SL_SET_RESOLUTION:
        if (m->page == SL_RESOLUTION && sl_resolution_valid((unsigned)arg)) {
            m->resolution = (sl_resolution)arg;
            emit(m, SL_CMD_SAVE);
            back(m);
        }
        break;
    case SL_SOUND:
        if (m->page == SL_AV_SETTINGS && !m->streaming) {
            m->store.sound = !m->store.sound;
            emit(m, SL_CMD_SAVE);
        }
        break;
    case SL_FEC:
        if (m->page == SL_NETWORK_SETTINGS && !m->streaming) {
            m->store.unreliable_fec = !m->store.unreliable_fec;
            emit(m, SL_CMD_SAVE);
        }
        break;
    case SL_RETRY:
        if (m->page == SL_ERROR && !m->ending_game && !m->cancel_only_error) {
            m->pairing_code[0] = 0;
            ++m->generation;
            page(m, m->intent.type == SL_CMD_REMOTE_PAIR ? SL_PAIRING : SL_CONNECTING);
            emit(m, m->intent.type == SL_CMD_REMOTE_PAIR ? SL_CMD_REMOTE_PAIR
                    : m->intent.host.id ? SL_CMD_STREAM : SL_CMD_CANCEL);
        }
        break;
    default:
        break;
    }
    sl_ui_layout(m);
}
void sl_ui_action(sl_ui_model *m, sl_action a, int arg) {
    if (a == SL_ACCEPT) {
        action(m, a, arg);
        return;
    } /* Delegates to the actual control once. */
    sl_page before = m->page;
    int focus = m->focus, host = m->store.registry.selected;
    uint32_t quality = m->store.quality;
    bool sound = m->store.sound, leaving = m->leaving;
    bool fec = m->store.unreliable_fec, update_check = m->update_check;
    bool skip_update = m->skip_update;
    sl_guide_key guide_key = m->guide_key;
    sl_language language = sl_i18n_language();
    char input[64];
    memcpy(input, m->input, sizeof(input));
    action(m, a, arg);
    sl_ui_cue cue = SL_CUE_NONE;
    if (before != m->page || leaving != m->leaving)
        cue = a == SL_BACK || a == SL_CONFIRM_STOP || a == SL_CONFIRM_EXIT ? SL_CUE_BACK
                                                                           : SL_CUE_CONFIRM;
    else if (sound != m->store.sound || fec != m->store.unreliable_fec ||
             update_check != m->update_check || skip_update != m->skip_update ||
             guide_key != m->guide_key ||
             quality != m->store.quality ||
             language != sl_i18n_language())
        cue = SL_CUE_TOGGLE;
    else if (strcmp(input, m->input))
        cue = a == SL_ERASE ? SL_CUE_BACK : SL_CUE_MOVE;
    else if (focus != m->focus || host != m->store.registry.selected)
        cue = SL_CUE_MOVE;
    if (cue == SL_CUE_MOVE) {
        if (m->move_sound_at && m->now - m->move_sound_at < 65)
            return;
        m->move_sound_at = m->now;
    }
    if (cue != SL_CUE_NONE) {
        m->cue = cue;
        ++m->cue_serial;
    }
}
int sl_ui_hit(const sl_layout *l, int x, int y) {
    x -= l->offset_x;
    y -= l->offset_y;
    for (int i = l->count - 1; i >= 0; --i) {
        const sl_control *c = &l->controls[i];
        if (c->disabled)
            continue;
        if (c->action == SL_RECENT && (x < 40 || x >= 1240))
            continue;
        if (x >= c->x && y >= c->y && x < c->x + c->w && y < c->y + c->h)
            return c->id;
    }
    return 0;
}
void sl_ui_activate(sl_ui_model *m, int id) {
    if (m->leaving)
        return;
    for (int i = 0; i < m->layout.count; ++i)
        if (m->layout.controls[i].id == id) {
            sl_control c = m->layout.controls[i];
            if (c.disabled)
                return;
            if (!m->layout.compact && (m->page != SL_HOME || c.action == SL_RECENT))
                m->focus = id;
            sl_ui_action(m, c.action, c.arg);
            return;
        }
}

bool sl_ui_pair_prompt_visible(const sl_ui_model *m) {
    return m->page == SL_PAIRING && m->pairing_code[0] && m->now >= m->pair_code_at + 1800;
}
