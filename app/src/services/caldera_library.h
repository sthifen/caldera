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

typedef struct sl_caldera_library {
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
    SL_CALDERA_REQ_FPS
} sl_caldera_request;

/* Parsea el TSV de /api/library. Devuelve el número de juegos leídos. */
int sl_caldera_parse(const char *tsv, size_t size, sl_caldera_game *out, int capacity);
