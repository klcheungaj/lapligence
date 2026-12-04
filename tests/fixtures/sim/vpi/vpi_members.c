#include "vpi_user.h"
#include <stddef.h>
#include <string.h>

static vpiHandle src, bus, out, v;

static PLI_UINT32 now(void) {
    s_vpi_time time = {0};
    time.type = vpiSimTime;
    vpi_get_time(NULL, &time);
    return time.low;
}

// The value of `object` as hexadecimal text, copied into `text`: the
// simulator owns the string vpi_get_value returns until its next call.
static const char* hex(vpiHandle object, char* text, size_t size) {
    s_vpi_value value = {0};
    value.format = vpiHexStrVal;
    vpi_get_value(object, &value);
    strncpy(text, value.value.str, size - 1);
    text[size - 1] = '\0';
    return text;
}

static PLI_INT32 out_changed(p_cb_data data) {
    vpi_printf("%u change out=%s\n", (unsigned)now(), data->value->value.str);
    return 0;
}

static void put(vpiHandle object, const char* text, PLI_INT32 flags) {
    s_vpi_value value = {0};
    value.format = vpiHexStrVal;
    value.value.str = (PLI_BYTE8*)text;
    (void)vpi_put_value(object, &value, NULL, flags);
}

// One step of the schedule, at the time its callback was registered for.
static PLI_INT32 step(p_cb_data data) {
    PLI_UINT32 at = now();
    char texts[3][16];
    // Each line is printed before its put: when the members that read the
    // object are evaluated again is the simulator's choice (4.7).
    switch ((int)(PLI_INT32)(long)data->user_data) {
    case 0:
        vpi_printf("%u read bus=%s out=%s v=%s\n", (unsigned)at, hex(bus, texts[0], 16),
                   hex(out, texts[1], 16), hex(v, texts[2], 16));
        break;
    case 1:
        vpi_printf("%u put src=9\n", (unsigned)at);
        put(src, "9", vpiNoDelay);
        break;
    case 2:
        vpi_printf("%u force v=f\n", (unsigned)at);
        put(v, "f", vpiForceFlag);
        break;
    case 3:
        vpi_printf("%u release v\n", (unsigned)at);
        put(v, "0", vpiReleaseFlag);
        break;
    }
    return 0;
}

static void at(PLI_UINT32 time, long action) {
    s_vpi_time delay = {0};
    delay.type = vpiSimTime;
    delay.low = time;
    s_cb_data data = {0};
    data.reason = cbAfterDelay;
    data.cb_rtn = step;
    data.time = &delay;
    data.user_data = (PLI_BYTE8*)action;
    (void)vpi_register_cb(&data);
}

static PLI_INT32 start(p_cb_data data) {
    (void)data;
    src = vpi_handle_by_name((PLI_BYTE8*)"tb.src", NULL);
    bus = vpi_handle_by_name((PLI_BYTE8*)"tb.bus", NULL);
    out = vpi_handle_by_name((PLI_BYTE8*)"tb.out", NULL);
    v = vpi_handle_by_name((PLI_BYTE8*)"tb.v", NULL);
    static s_vpi_time time = {vpiSuppressTime, 0, 0, 0.0};
    static s_vpi_value value = {vpiHexStrVal, {0}};
    s_cb_data change = {0};
    change.reason = cbValueChange;
    change.cb_rtn = out_changed;
    change.obj = out;
    change.time = &time;
    change.value = &value;
    (void)vpi_register_cb(&change);
    static const PLI_UINT32 reads[] = {1, 6, 11, 16, 18, 20, 22};
    unsigned i;
    for (i = 0; i < sizeof reads / sizeof reads[0]; ++i) at(reads[i], 0);
    at(17, 1);
    at(19, 2);
    at(21, 3);
    return 0;
}

static void register_callbacks(void) {
    s_cb_data data = {0};
    data.reason = cbStartOfSimulation;
    data.cb_rtn = start;
    (void)vpi_register_cb(&data);
}

void (*vlog_startup_routines[])(void) = {register_callbacks, NULL};
