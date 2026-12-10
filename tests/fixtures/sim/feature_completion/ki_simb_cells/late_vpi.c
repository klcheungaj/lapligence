/* simb-cells late_vpi.sv companion: value-change callbacks on the array cell
 * tb.xs[2] and on tb.v and tb.w, registered in that order. Portable C11. */
#include "vpi_user.h"
#include <string.h>

static PLI_INT32 changed(p_cb_data data)
{
    /* Declaration initializers are no value change here; some tools report one. */
    if (!data->time || data->time->low == 0) return 0;
    vpi_printf("%u vpi %s=%d\n", data->time->low, (const char*)data->user_data,
               (int)data->value->value.integer);
    return 0;
}

static void watch(vpiHandle object, const char* name)
{
    static s_vpi_time times[3];
    static s_vpi_value values[3];
    static int used;
    s_cb_data data;
    memset(&data, 0, sizeof(data));
    times[used].type = vpiSimTime;
    values[used].format = vpiIntVal;
    data.reason = cbValueChange;
    data.cb_rtn = changed;
    data.obj = object;
    data.time = &times[used];
    data.value = &values[used++];
    data.user_data = (PLI_BYTE8*)name;
    vpi_register_cb(&data);
}

static PLI_INT32 started(p_cb_data data)
{
    (void)data;
    watch(vpi_handle_by_index(vpi_handle_by_name((PLI_BYTE8*)"tb.xs", NULL), 2), "xs[2]");
    watch(vpi_handle_by_name((PLI_BYTE8*)"tb.v", NULL), "v");
    watch(vpi_handle_by_name((PLI_BYTE8*)"tb.w", NULL), "w");
    return 0;
}

static void startup(void)
{
    s_cb_data data;
    memset(&data, 0, sizeof(data));
    data.reason = cbStartOfSimulation;
    data.cb_rtn = started;
    vpi_register_cb(&data);
}

void (*vlog_startup_routines[])(void) = {startup, NULL};
