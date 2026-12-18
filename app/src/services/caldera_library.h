#pragma once
/* Caldera: biblioteca de Steam de la PC, servida por el ayudante (caldera/ayudante.py). */
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define SL_CALDERA_MAX  768
#define SL_CALDERA_PORT 8796

typedef struct sl_caldera_game {
    uint32_t appid, last_played, minutes;
    bool installed;
    char name[88];
} sl_caldera_game;

/* Ajustes de transmisión que manda la PC (app de escritorio). rev 0 = no tocar nada. */
typedef struct sl_caldera_settings {
    uint32_t rev, quality, bitrate_kbps, resolution;
    bool fec;
} sl_caldera_settings;

/* Ajustes de la PC para la pantalla de Ajustes de Caldera (/api/config). */
typedef struct sl_caldera_config {
    bool valid, close, fps;
    bool preparing; /* La PC está abriendo Steam en Modo Switch: esperar. */
    int wowlan; /* -1 no aplica (sin WiFi), 0 apagado, 1 activado */
    uint32_t grace, width, height, hz;
} sl_caldera_config;

typedef struct sl_caldera_library {
    sl_caldera_settings settings;
    sl_caldera_config config;
    uint64_t revision; /* Sube con cada lista nueva; 0 = nunca llegó. */
    uint64_t host_id;  /* PC a la que pertenece la lista. */
    int count;
    sl_caldera_game games[SL_CALDERA_MAX];
} sl_caldera_library;

/* Peticiones de la interfaz hacia el ayudante. */
typedef enum sl_caldera_request {
    SL_CALDERA_REQ_NONE,
    SL_CALDERA_REQ_INSTALL,
    SL_CALDERA_REQ_SUSPEND,
    SL_CALDERA_REQ_WAKE,
    SL_CALDERA_REQ_FPS,
    SL_CALDERA_REQ_CONFIG,  /* POST /api/config?<arg> */
    SL_CALDERA_REQ_RESTART, /* reinicia el Modo Switch en la PC */
    SL_CALDERA_REQ_GO       /* POST /api/ir/<arg>: pantalla de Big Picture */
} sl_caldera_request;

/* Parsea el TSV de /api/library. Devuelve el número de juegos leídos. */
bool sl_caldera_parse_config(const char *text, size_t size, sl_caldera_config *out);
bool sl_caldera_parse_settings(const char *text, size_t size, sl_caldera_settings *out);
int sl_caldera_parse(const char *tsv, size_t size, sl_caldera_game *out, int capacity);
