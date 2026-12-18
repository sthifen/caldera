#include "caldera.h"
#include "build_identity.h"
#include "http_route.h"
#include "platform/system.h"
#include <arpa/inet.h>
#include <curl/curl.h>
#include <netinet/in.h>
#include <pthread.h>
#include <sys/socket.h>
#include <unistd.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define ART_SLOTS    24
#define LIST_LIMIT   (256 * 1024)
#define ART_LIMIT    (512 * 1024)
#define REFRESH_MS   20000
#define PREPARING_MS 2000 /* Steam abriéndose en la PC: mirar seguido. */
#define RETRY_MS     4000 /* Aún sin respuesta completa del ayudante. */
#define RETRY_ART_MS 15000

enum art_state { ART_EMPTY, ART_QUEUED, ART_LOADING, ART_READY, ART_FAILED };
typedef struct art_slot {
    uint32_t appid;
    sl_caldera_art kind;
    enum art_state state;
    uint64_t touched, retry;
    sl_artwork_image image;
} art_slot;

struct sl_caldera {
    pthread_t worker;
    pthread_mutex_t lock;
    pthread_cond_t wake;
    atomic_bool stop, paused;
    bool curl_ready;
    /* Protegido por lock. */
    char address[64];
    uint64_t host_id, host_generation, next_refresh, tick;
    sl_caldera_library *library; /* Última lista; revision 0 si no hay. */
    uint64_t cache_generation;   /* Generación cuya lista guardada ya se cargó. */
    uint64_t info_generation;    /* Generación cuya MAC ya se pidió a la PC. */
    char mac[18], broadcast[16]; /* Para despertar la PC (paquete mágico). */
    art_slot art[ART_SLOTS];
    struct {
        sl_caldera_request request;
        uint32_t appid;
        char arg[96];
    } orders[4];
    int order_count;
};

typedef struct buffer {
    sl_caldera *owner;
    unsigned char *data;
    size_t size, limit;
} buffer;

static int progress(void *ctx, curl_off_t t, curl_off_t n, curl_off_t ut, curl_off_t un) {
    (void)t, (void)n, (void)ut, (void)un;
    return atomic_load(&((sl_caldera *)ctx)->stop) ? 1 : 0;
}
static size_t receive(char *data, size_t size, size_t count, void *ctx) {
    buffer *b = ctx;
    if (atomic_load(&b->owner->stop) || (size && count > (b->limit - b->size) / size))
        return 0;
    size_t bytes = size * count;
    unsigned char *next = realloc(b->data, b->size + bytes + 1);
    if (!next)
        return 0;
    b->data = next;
    memcpy(b->data + b->size, data, bytes);
    b->size += bytes;
    b->data[b->size] = 0;
    return bytes;
}

/* HTTP plano en la red local: dirección IP directa, sin DNS ni TLS. */
static bool request(sl_caldera *c, const char *address, const char *path, bool post, size_t limit,
                    unsigned char **data, size_t *size) {
    char url[160];
    snprintf(url, sizeof(url), "http://%s:%d%s", address, SL_CALDERA_PORT, path);
    CURL *h = curl_easy_init();
    if (!h)
        return false;
    buffer b = {.owner = c, .limit = limit};
    curl_easy_setopt(h, CURLOPT_URL, url);
    curl_easy_setopt(h, CURLOPT_NOSIGNAL, 1L);
    curl_easy_setopt(h, CURLOPT_CONNECTTIMEOUT_MS, 2500L);
    curl_easy_setopt(h, CURLOPT_TIMEOUT_MS, 8000L);
    curl_easy_setopt(h, CURLOPT_USERAGENT, "Caldera/" NSL_SEMANTIC_VERSION);
    curl_easy_setopt(h, CURLOPT_WRITEFUNCTION, receive);
    curl_easy_setopt(h, CURLOPT_WRITEDATA, &b);
    curl_easy_setopt(h, CURLOPT_NOPROGRESS, 0L);
    curl_easy_setopt(h, CURLOPT_XFERINFOFUNCTION, progress);
    curl_easy_setopt(h, CURLOPT_XFERINFODATA, c);
    if (post) {
        curl_easy_setopt(h, CURLOPT_POST, 1L);
        curl_easy_setopt(h, CURLOPT_POSTFIELDS, "");
    }
    CURLcode result = curl_easy_perform(h);
    long code = 0;
    curl_easy_getinfo(h, CURLINFO_RESPONSE_CODE, &code);
    curl_easy_cleanup(h);
    if (result != CURLE_OK || code != 200) {
        free(b.data);
        return false;
    }
    if (data) {
        *data = b.data;
        *size = b.size;
    } else
        free(b.data);
    return true;
}


/* ---- Archivos en la SD: lista y datos para despertar, por PC ---- */
static void data_path(uint64_t host_id, const char *ext, char *out, size_t size) {
    snprintf(out, size, "%s/caldera-%016llx.%s", sl_system_data_dir(), (unsigned long long)host_id,
             ext);
}
static void write_file(const char *path, const void *data, size_t size) {
    char tmp[600];
    snprintf(tmp, sizeof(tmp), "%s.tmp", path);
    FILE *f = fopen(tmp, "wb");
    if (!f)
        return;
    bool ok = fwrite(data, 1, size, f) == size;
    if (fclose(f) || !ok || rename(tmp, path))
        unlink(tmp);
}
static unsigned char *read_file(const char *path, size_t limit, size_t *size) {
    FILE *f = fopen(path, "rb");
    if (!f)
        return NULL;
    unsigned char *data = malloc(limit + 1);
    size_t n = data ? fread(data, 1, limit, f) : 0;
    fclose(f);
    if (!data || !n) {
        free(data);
        return NULL;
    }
    data[n] = 0;
    *size = n;
    return data;
}
static void parse_info(const char *text, char *mac, size_t mac_size, char *brd, size_t brd_size) {
    const char *m = strstr(text, "mac="), *b = strstr(text, "broadcast=");
    if (m && sscanf(m + 4, "%17[0-9a-fA-F:]", mac) != 1)
        mac[0] = 0;
    if (b && sscanf(b + 10, "%15[0-9.]", brd) != 1)
        brd[0] = 0;
    (void)mac_size, (void)brd_size;
}
static void send_magic(const char *mac_text, const char *broadcast, const char *address) {
    unsigned v[6];
    if (sscanf(mac_text, "%x:%x:%x:%x:%x:%x", &v[0], &v[1], &v[2], &v[3], &v[4], &v[5]) != 6)
        return;
    unsigned char packet[102];
    memset(packet, 0xff, 6);
    for (int i = 0; i < 16; ++i)
        for (int k = 0; k < 6; ++k)
            packet[6 + i * 6 + k] = (unsigned char)v[k];
    int s = socket(AF_INET, SOCK_DGRAM, 0);
    if (s < 0)
        return;
    int yes = 1;
    setsockopt(s, SOL_SOCKET, SO_BROADCAST, &yes, sizeof(yes));
    const char *targets[3] = {"255.255.255.255", broadcast, address};
    for (int round = 0; round < 3; ++round)
        for (int t = 0; t < 3; ++t) {
            if (!targets[t] || !targets[t][0])
                continue;
            struct sockaddr_in to = {.sin_family = AF_INET};
            if (inet_pton(AF_INET, targets[t], &to.sin_addr) != 1)
                continue;
            unsigned short ports[2] = {9, 7};
            for (int p = 0; p < 2; ++p) {
                to.sin_port = htons(ports[p]);
                sendto(s, packet, sizeof(packet), 0, (struct sockaddr *)&to, sizeof(to));
            }
        }
    close(s);
}

/* Devuelve cuánto esperar hasta la próxima consulta. */
static uint64_t refresh_library(sl_caldera *c, const char *address, uint64_t host_id,
                            uint64_t generation) {
    uint64_t wait = REFRESH_MS;
    unsigned char *data = NULL;
    size_t size = 0;
    if (!request(c, address, "/api/library", false, LIST_LIMIT, &data, &size))
        return RETRY_MS;
    sl_caldera_library *fresh = malloc(sizeof(*fresh));
    if (fresh) {
        fresh->count = sl_caldera_parse((const char *)data, size, fresh->games, SL_CALDERA_MAX);
        fresh->host_id = host_id;
        memset(&fresh->settings, 0, sizeof(fresh->settings));
        unsigned char *text = NULL;
        size_t text_size = 0;
        if (request(c, address, "/api/settings", false, 1024, &text, &text_size))
            sl_caldera_parse_settings((const char *)text, text_size, &fresh->settings);
        free(text);
        text = NULL;
        memset(&fresh->config, 0, sizeof(fresh->config));
        if (request(c, address, "/api/config", false, 1024, &text, &text_size))
            sl_caldera_parse_config((const char *)text, text_size, &fresh->config);
        free(text);
        if (fresh->config.preparing)
            wait = PREPARING_MS;
        if (fresh->count) {
            char path[600];
            data_path(host_id, "tsv", path, sizeof(path));
            write_file(path, data, size);
        }
        pthread_mutex_lock(&c->lock);
        bool same = c->host_generation == generation;
        bool changed = c->library->host_id != host_id || c->library->count != fresh->count ||
                       memcmp(&c->library->settings, &fresh->settings, sizeof(fresh->settings)) ||
                       memcmp(&c->library->config, &fresh->config, sizeof(fresh->config)) ||
                       memcmp(c->library->games, fresh->games,
                              sizeof(fresh->games[0]) * (size_t)fresh->count);
        if (same && changed && fresh->count) {
            fresh->revision = c->library->revision + 1;
            sl_caldera_library *old = c->library;
            c->library = fresh;
            fresh = old;
        }
        pthread_mutex_unlock(&c->lock);
        free(fresh);
    }
    free(data);
    return wait;
}

static void *worker(void *ctx) {
    sl_caldera *c = ctx;
    pthread_mutex_lock(&c->lock);
    while (!atomic_load(&c->stop)) {
        uint64_t now = sl_system_now();
        char address[64];
        snprintf(address, sizeof(address), "%s", c->address);
        uint64_t host_id = c->host_id, generation = c->host_generation;
        bool paused = atomic_load(&c->paused);
        if (!address[0]) {
            pthread_cond_wait(&c->wake, &c->lock);
            continue;
        }
        /* 0) Al cambiar de PC: lista y MAC guardadas en la SD, sin esperar a la red. */
        if (c->cache_generation != generation) {
            c->cache_generation = generation;
            c->mac[0] = c->broadcast[0] = 0;
            pthread_mutex_unlock(&c->lock);
            char path[600];
            size_t size = 0;
            data_path(host_id, "tsv", path, sizeof(path));
            unsigned char *data = read_file(path, LIST_LIMIT, &size);
            sl_caldera_library *cached = data ? malloc(sizeof(*cached)) : NULL;
            if (cached) {
                cached->count = sl_caldera_parse((const char *)data, size, cached->games, SL_CALDERA_MAX);
                cached->host_id = host_id;
                memset(&cached->settings, 0, sizeof(cached->settings));
                memset(&cached->config, 0, sizeof(cached->config));
            }
            free(data);
            char mac[18] = "", brd[16] = "";
            data_path(host_id, "wake", path, sizeof(path));
            data = read_file(path, 512, &size);
            if (data)
                parse_info((const char *)data, mac, sizeof(mac), brd, sizeof(brd));
            free(data);
            pthread_mutex_lock(&c->lock);
            if (c->host_generation == generation) {
                snprintf(c->mac, sizeof(c->mac), "%s", mac);
                snprintf(c->broadcast, sizeof(c->broadcast), "%s", brd);
                if (cached && cached->count && c->library->host_id != host_id) {
                    cached->revision = c->library->revision + 1;
                    sl_caldera_library *old = c->library;
                    c->library = cached;
                    cached = old;
                }
            }
            free(cached);
            continue;
        }
        /* 1) Órdenes: siempre, aunque esté en pausa (suspender durante el stream). */
        if (c->order_count) {
            sl_caldera_request req = c->orders[0].request;
            uint32_t appid = c->orders[0].appid;
            char arg[96];
            snprintf(arg, sizeof(arg), "%s", c->orders[0].arg);
            memmove(&c->orders[0], &c->orders[1], sizeof(c->orders[0]) * (size_t)--c->order_count);
            pthread_mutex_unlock(&c->lock);
            if (req == SL_CALDERA_REQ_WAKE) {
                pthread_mutex_lock(&c->lock);
                char mac[18], brd[16];
                snprintf(mac, sizeof(mac), "%s", c->mac);
                snprintf(brd, sizeof(brd), "%s", c->broadcast);
                pthread_mutex_unlock(&c->lock);
                send_magic(mac, brd, address);
                pthread_mutex_lock(&c->lock);
                continue;
            }
            char path[160];
            if (req == SL_CALDERA_REQ_INSTALL)
                snprintf(path, sizeof(path), "/api/install/%u", (unsigned)appid);
            else if (req == SL_CALDERA_REQ_FPS)
                snprintf(path, sizeof(path), "/api/fps");
            else if (req == SL_CALDERA_REQ_CONFIG)
                snprintf(path, sizeof(path), "/api/config?%s", arg);
            else if (req == SL_CALDERA_REQ_GO)
                snprintf(path, sizeof(path), "/api/ir/%s", arg);
            else if (req == SL_CALDERA_REQ_RESTART)
                snprintf(path, sizeof(path), "/api/modo-switch");
            else
                snprintf(path, sizeof(path), "/api/suspend");
            unsigned char *reply = NULL;
            size_t reply_size = 0;
            bool ok = request(c, address, path, true, 4096, &reply, &reply_size);
            sl_caldera_config cfg;
            bool have = false;
            if (ok && req == SL_CALDERA_REQ_CONFIG)
                have = sl_caldera_parse_config((const char *)reply, reply_size, &cfg);
            free(reply);
            pthread_mutex_lock(&c->lock);
            if (have && c->library->host_id == host_id) {
                c->library->config = cfg;
                c->library->revision++; /* La interfaz ve el valor nuevo. */
            } else if (ok && req == SL_CALDERA_REQ_FPS && c->library->config.valid) {
                c->library->config.fps = !c->library->config.fps;
                c->library->revision++;
            }
            continue;
        }
        if (paused) {
            pthread_cond_wait(&c->wake, &c->lock);
            continue;
        }
        /* 2) Lista. */
        if (now >= c->next_refresh) {
            c->next_refresh = now + REFRESH_MS;
            pthread_mutex_unlock(&c->lock);
            uint64_t next_wait = refresh_library(c, address, host_id, generation);
            bool need_info = c->info_generation != generation;
            if (need_info) {
                unsigned char *info = NULL;
                size_t size = 0;
                if (request(c, address, "/api/info", false, 4096, &info, &size)) {
                    char mac[18] = "", brd[16] = "";
                    parse_info((const char *)info, mac, sizeof(mac), brd, sizeof(brd));
                    if (mac[0]) {
                        char path[600];
                        data_path(host_id, "wake", path, sizeof(path));
                        write_file(path, info, size);
                        pthread_mutex_lock(&c->lock);
                        if (c->host_generation == generation) {
                            snprintf(c->mac, sizeof(c->mac), "%s", mac);
                            snprintf(c->broadcast, sizeof(c->broadcast), "%s", brd);
                            c->info_generation = generation;
                        }
                        pthread_mutex_unlock(&c->lock);
                    }
                }
                free(info);
            }
            pthread_mutex_lock(&c->lock);
            if (c->host_generation == generation && c->next_refresh)
                c->next_refresh = sl_system_now() + next_wait;
            continue;
        }
        /* 3) Arte: el pedido más reciente primero (lo que está en pantalla). */
        art_slot *next = NULL;
        for (int i = 0; i < ART_SLOTS; ++i) {
            art_slot *s = &c->art[i];
            if (s->state == ART_FAILED && now >= s->retry)
                s->state = ART_QUEUED;
            if (s->state == ART_QUEUED && (!next || s->touched > next->touched))
                next = s;
        }
        if (next) {
            next->state = ART_LOADING;
            uint32_t appid = next->appid;
            sl_caldera_art kind = next->kind;
            pthread_mutex_unlock(&c->lock);
            char path[64];
            snprintf(path, sizeof(path), "/art/%u/%s.jpg", (unsigned)appid,
                     kind == SL_CALDERA_HERO ? "hero" : "cover");
            unsigned char *data = NULL;
            size_t size = 0;
            sl_artwork_image image = {0};
            bool ok = request(c, address, path, false, ART_LIMIT, &data, &size) &&
                      sl_artwork_decode(data, size, &image);
            free(data);
            pthread_mutex_lock(&c->lock);
            if (next->state == ART_LOADING && next->appid == appid && next->kind == kind) {
                if (ok) {
                    next->image = image;
                    next->state = ART_READY;
                } else {
                    next->state = ART_FAILED;
                    next->retry = sl_system_now() + RETRY_ART_MS;
                }
            } else
                free(image.pixels);
            continue;
        }
        /* Nada que hacer: dormir hasta la próxima lista o un pedido. */
        struct timespec until;
        clock_gettime(CLOCK_REALTIME, &until);
        uint64_t wait = c->next_refresh > now ? c->next_refresh - now : 0;
        if (wait > 1000)
            wait = 1000;
        until.tv_sec += (time_t)(wait / 1000);
        until.tv_nsec += (long)(wait % 1000) * 1000000L;
        if (until.tv_nsec >= 1000000000L) {
            until.tv_sec++;
            until.tv_nsec -= 1000000000L;
        }
        pthread_cond_timedwait(&c->wake, &c->lock, &until);
    }
    pthread_mutex_unlock(&c->lock);
    return NULL;
}

sl_caldera *sl_caldera_create(void) {
    sl_caldera *c = calloc(1, sizeof(*c));
    if (!c)
        return NULL;
    c->library = calloc(1, sizeof(*c->library));
    if (!c->library || !sl_http_global_acquire()) {
        free(c->library);
        free(c);
        return NULL;
    }
    c->curl_ready = true;
    pthread_mutex_init(&c->lock, NULL);
    pthread_cond_init(&c->wake, NULL);
    if (pthread_create(&c->worker, NULL, worker, c)) {
        sl_http_global_release();
        pthread_cond_destroy(&c->wake);
        pthread_mutex_destroy(&c->lock);
        free(c->library);
        free(c);
        return NULL;
    }
    return c;
}

void sl_caldera_set_host(sl_caldera *c, uint64_t host_id, const char *address) {
    if (!c)
        return;
    if (!address)
        address = "";
    pthread_mutex_lock(&c->lock);
    if (c->host_id != host_id || strcmp(c->address, address)) {
        c->host_id = host_id;
        snprintf(c->address, sizeof(c->address), "%s", address);
        c->host_generation++;
        c->next_refresh = 0;
        for (int i = 0; i < ART_SLOTS; ++i)
            if (c->art[i].state == ART_FAILED)
                c->art[i].state = ART_QUEUED;
        pthread_cond_signal(&c->wake);
    }
    pthread_mutex_unlock(&c->lock);
}

void sl_caldera_pause(sl_caldera *c, bool paused) {
    if (!c || atomic_exchange(&c->paused, paused) == paused)
        return;
    pthread_mutex_lock(&c->lock);
    if (!paused)
        c->next_refresh = 0; /* Al volver a la portada, lista fresca. */
    pthread_cond_signal(&c->wake);
    pthread_mutex_unlock(&c->lock);
}

bool sl_caldera_snapshot(sl_caldera *c, uint64_t have, sl_caldera_library *out) {
    if (!c)
        return false;
    pthread_mutex_lock(&c->lock);
    bool newer = c->library->revision > have;
    if (newer)
        *out = *c->library;
    pthread_mutex_unlock(&c->lock);
    return newer;
}

void sl_caldera_request_art(sl_caldera *c, uint32_t appid, sl_caldera_art kind) {
    if (!c || !appid)
        return;
    pthread_mutex_lock(&c->lock);
    uint64_t tick = ++c->tick;
    art_slot *free_slot = NULL, *oldest = NULL;
    for (int i = 0; i < ART_SLOTS; ++i) {
        art_slot *s = &c->art[i];
        if (s->state != ART_EMPTY && s->appid == appid && s->kind == kind) {
            s->touched = tick;
            pthread_mutex_unlock(&c->lock);
            return;
        }
        if (s->state == ART_EMPTY && !free_slot)
            free_slot = s;
        /* Reemplazable: pedido viejo aún no cargado o resultado sin recoger. */
        if (s->state != ART_LOADING && s->state != ART_EMPTY &&
            (!oldest || s->touched < oldest->touched))
            oldest = s;
    }
    art_slot *s = free_slot ? free_slot : oldest;
    if (s) {
        free(s->image.pixels);
        *s = (art_slot){.appid = appid, .kind = kind, .state = ART_QUEUED, .touched = tick};
        pthread_cond_signal(&c->wake);
    }
    pthread_mutex_unlock(&c->lock);
}

bool sl_caldera_take_art(sl_caldera *c, uint32_t appid, sl_caldera_art kind,
                         sl_artwork_image *out) {
    if (!c)
        return false;
    bool ok = false;
    pthread_mutex_lock(&c->lock);
    for (int i = 0; i < ART_SLOTS; ++i) {
        art_slot *s = &c->art[i];
        if (s->state == ART_READY && s->appid == appid && s->kind == kind) {
            *out = s->image;
            *s = (art_slot){0};
            ok = true;
            break;
        }
    }
    pthread_mutex_unlock(&c->lock);
    return ok;
}

void sl_caldera_send(sl_caldera *c, sl_caldera_request request, uint32_t appid, const char *arg) {
    if (!c || request == SL_CALDERA_REQ_NONE)
        return;
    pthread_mutex_lock(&c->lock);
    if (c->order_count < 4) {
        c->orders[c->order_count].request = request;
        c->orders[c->order_count].appid = appid;
        snprintf(c->orders[c->order_count].arg, sizeof(c->orders[0].arg), "%s", arg ? arg : "");
        c->order_count++;
        pthread_cond_signal(&c->wake);
    }
    pthread_mutex_unlock(&c->lock);
}

void sl_caldera_destroy(sl_caldera *c) {
    if (!c)
        return;
    atomic_store(&c->stop, true);
    pthread_mutex_lock(&c->lock);
    pthread_cond_signal(&c->wake);
    pthread_mutex_unlock(&c->lock);
    pthread_join(c->worker, NULL);
    for (int i = 0; i < ART_SLOTS; ++i)
        free(c->art[i].image.pixels);
    if (c->curl_ready)
        sl_http_global_release();
    pthread_cond_destroy(&c->wake);
    pthread_mutex_destroy(&c->lock);
    free(c->library);
    free(c);
}
