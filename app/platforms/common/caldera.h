#pragma once
/* Cliente del ayudante de Caldera en la PC: biblioteca, portadas y órdenes. */
#include "artwork.h"
#include "services/caldera_library.h"
#include <stdbool.h>
#include <stdint.h>

typedef struct sl_caldera sl_caldera;

typedef enum sl_caldera_art { SL_CALDERA_COVER, SL_CALDERA_HERO } sl_caldera_art;

sl_caldera *sl_caldera_create(void);
/* PC actual; NULL o "" detiene las consultas. Pide la lista enseguida si cambia. */
void sl_caldera_set_host(sl_caldera *, uint64_t host_id, const char *address);
void sl_caldera_pause(sl_caldera *, bool paused);
/* Copia la lista si es más nueva que `have`. */
bool sl_caldera_snapshot(sl_caldera *, uint64_t have, sl_caldera_library *out);
/* Portadas: pedir no bloquea; take entrega una imagen decodificada (malloc del llamador). */
void sl_caldera_request_art(sl_caldera *, uint32_t appid, sl_caldera_art kind);
bool sl_caldera_take_art(sl_caldera *, uint32_t appid, sl_caldera_art kind, sl_artwork_image *out);
/* Orden asíncrona al ayudante. */
/* arg: solo para SL_CALDERA_REQ_CONFIG ("clave=valor&…"); puede ser NULL. */
void sl_caldera_send(sl_caldera *, sl_caldera_request request, uint32_t appid, const char *arg);
void sl_caldera_destroy(sl_caldera *);
