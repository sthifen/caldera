/* Caldera: elegir PC con −, vincular sin abrir Big Picture y recordar la última PC. */
#include "input/input_router.h"
#include "ui/ui_events.h"
#include "ui/ui_model.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>

static sl_caldera_library lib;

static void see(sl_ui_model *m, uint64_t id, const char *name, bool paired) {
    sl_host h = {.client_id = id, .instance_id = 10};
    snprintf(h.name, sizeof(h.name), "%s", name);
    snprintf(h.address, sizeof(h.address), "192.168.0.%d", (int)id);
    sl_host *known = sl_host_observe(&m->store.registry, &h, m->now);
    known->paired = paired;
}
static sl_ui_model fresh(void) {
    sl_auth_store s = {0};
    sl_host_registry_init(&s.registry);
    s.bitrate_kbps = UINT32_MAX;
    sl_ui_model m;
    sl_ui_init(&m, &s);
    m.caldera_on = true;
    m.now = m.caldera_started = 100000;
    return m;
}
static void library_of(sl_ui_model *m, int index) {
    memset(&lib, 0, sizeof(lib));
    lib.host_id = m->store.registry.hosts[index].id;
    lib.count = 1;
    lib.revision = 1;
    lib.games[0] = (sl_caldera_game){.appid = 420530, .installed = true, .name = "OneShot"};
    m->caldera = &lib;
    sl_ui_layout(m);
}
static void press(sl_ui_model *m, int key) {
    sl_input_router r;
    sl_input_init(&r, m, NULL, NULL, NULL);
    sl_input_event e = {.type = SL_BUTTON, .code = key, .value = 1};
    sl_input_event_handle(&r, &e, m->now);
}
static void tick(sl_ui_model *m, int ms) {
    for (; ms > 0; ms -= 50)
        sl_ui_tick(m, m->now + 50);
}

int main(void) {
    sl_command cmd;
    /* − abre la lista desde la biblioteca; A cambia de PC sin transmitir nada. */
    sl_ui_model m = fresh();
    see(&m, 1, "Fedora", true);
    see(&m, 2, "Steven", true);
    library_of(&m, 0);
    assert(sl_ui_caldera(&m));
    press(&m, SL_KEY_MINUS);
    assert(m.caldera_pcs && m.caldera_pcs_sel == 0);
    press(&m, SL_KEY_DOWN);
    press(&m, SL_KEY_A);
    assert(!m.caldera_pcs && m.store.registry.selected == 1 && m.page == SL_HOME);
    assert(!sl_ui_take_command(&m, &cmd));
    /* Mientras llega la biblioteca, A no abre Big Picture; Y sí. */
    tick(&m, 100);
    assert(sl_ui_caldera_waiting(&m));
    press(&m, SL_KEY_A);
    assert(m.page == SL_HOME && !sl_ui_take_command(&m, &cmd));
    library_of(&m, 1);
    assert(sl_ui_caldera(&m) && !sl_ui_caldera_waiting(&m));
    press(&m, SL_KEY_A);
    assert(sl_ui_take_command(&m, &cmd) && cmd.type == SL_CMD_STREAM && cmd.game_id == 420530);

    /* Tocar: fila, y fuera de la hoja para cerrar. */
    m = fresh();
    see(&m, 1, "Fedora", true);
    see(&m, 2, "Steven", true);
    library_of(&m, 0);
    sl_ui_activate(&m, 64);
    assert(m.caldera_pcs);
    assert(sl_ui_hit(&m.layout, 200, 400) == SL_CALDERA_PC_ID - 1);
    sl_ui_activate(&m, sl_ui_hit(&m.layout, 200, 400));
    assert(!m.caldera_pcs);
    sl_ui_activate(&m, 64);
    sl_ui_activate(&m, sl_ui_hit(&m.layout, 900, SL_CALDERA_PCS_TOP + SL_CALDERA_PCS_ROW + 10));
    assert(!m.caldera_pcs && m.store.registry.selected == 1);

    /* PC nueva: muestra el código y al vincular vuelve a la biblioteca. */
    m = fresh();
    see(&m, 1, "Fedora", true);
    see(&m, 2, "Steven", false);
    press(&m, SL_KEY_MINUS);
    press(&m, SL_KEY_DOWN);
    press(&m, SL_KEY_A);
    assert(sl_ui_take_command(&m, &cmd) && cmd.type == SL_CMD_STREAM && !cmd.game_id);
    sl_runtime_event code = {.type = SL_EVENT_STREAM_AUTHORIZATION, .generation = m.generation};
    strcpy(code.text, "1234");
    sl_ui_runtime_event(&m, &code);
    sl_runtime_event ok = {.type = SL_EVENT_STREAM_RESUMED, .generation = m.generation, .host = cmd.host};
    ok.host.paired = true;
    ok.host.account = 7;
    sl_ui_runtime_event(&m, &ok);
    assert(m.page == SL_STOPPING && sl_ui_take_command(&m, &cmd) && cmd.type == SL_CMD_CANCEL);
    sl_runtime_event stopped = {.type = SL_EVENT_STOPPED, .generation = m.generation};
    sl_ui_runtime_event(&m, &stopped);
    tick(&m, 100);
    assert(m.page == SL_HOME && m.store.registry.selected == 1 && m.store.registry.hosts[1].paired);
    assert(sl_ui_take_command(&m, &cmd) && cmd.type == SL_CMD_SAVE && sl_ui_caldera_waiting(&m));

    /* Windows y Linux en la misma máquina: al abrir va sola a la encendida. */
    m = fresh();
    see(&m, 1, "Fedora", true);
    m.store.registry.hosts[0].observed = false;
    see(&m, 2, "Steven", true);
    assert(m.store.registry.selected == 0);
    tick(&m, 3000);
    assert(m.store.registry.selected == 1);
    /* Pero nunca le quita la PC a quien ya eligió. */
    m.store.registry.hosts[1].observed = false;
    see(&m, 1, "Fedora", true);
    tick(&m, 3000);
    assert(m.store.registry.selected == 1);

    /* Muchas PCs: cabe en el diseño y la última fila agrega. */
    m = fresh();
    for (int i = 0; i < SL_HOST_LIMIT; ++i)
        see(&m, 10 + i, "PC", true);
    library_of(&m, 0);
    press(&m, SL_KEY_MINUS);
    for (int i = 0; i < 40; ++i)
        press(&m, SL_KEY_DOWN);
    assert(m.caldera_pcs_sel == SL_HOST_LIMIT && m.layout.count <= 48);
    press(&m, SL_KEY_A);
    assert(sl_ui_adding_host(&m) && !m.caldera_pcs);
    puts("ok");
    return 0;
}
