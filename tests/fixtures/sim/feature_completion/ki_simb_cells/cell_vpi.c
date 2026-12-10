/* simb-cells cell_vpi.sv companion: a value-change callback on the array
 * cell tb.xs[2] and delayed puts into cells of tb.zs, which the design reads
 * at a constant and at a run-time index. Portable C11. */
#include "vpi_user.h"
#include <string.h>

static vpiHandle cell(const char* array, PLI_INT32 index)
{
    return vpi_handle_by_index(vpi_handle_by_name((PLI_BYTE8*)array, NULL), index);
}

static PLI_INT32 changed(p_cb_data data)
{
    /* Declaration initializers are no value change here; some tools report one. */
    if (!data->time || data->time->low == 0) return 0;
    vpi_printf("%u vpi xs[2]=%d\n", data->time->low, (int)data->value->value.integer);
    return 0;
}

static PLI_INT32 put(p_cb_data data)
{
    PLI_INT32 index = (PLI_INT32)(data->user_data[0] - '0');
    s_vpi_value value;
    memset(&value, 0, sizeof(value));
    value.format = vpiIntVal;
    value.value.integer = 40 + index;
    vpi_put_value(cell("tb.zs", index), &value, NULL, vpiNoDelay);
    return 0;
}

static void after(PLI_UINT32 delay, const char* index)
{
    static s_vpi_time times[3];
    static int used;
    s_cb_data data;
    memset(&data, 0, sizeof(data));
    times[used].type = vpiSimTime;
    times[used].low = delay;
    data.reason = cbAfterDelay;
    data.cb_rtn = put;
    data.time = &times[used++];
    data.user_data = (PLI_BYTE8*)index;
    vpi_register_cb(&data);
}

static PLI_INT32 started(p_cb_data data)
{
    static s_vpi_time time;
    static s_vpi_value value;
    s_cb_data watch;
    (void)data;
    memset(&watch, 0, sizeof(watch));
    time.type = vpiSimTime;
    value.format = vpiIntVal;
    watch.reason = cbValueChange;
    watch.cb_rtn = changed;
    watch.obj = cell("tb.xs", 2);
    watch.time = &time;
    watch.value = &value;
    vpi_register_cb(&watch);
    /* zs[3]: the constant reader only; zs[1]: the run-time reader (rd = 1);
     * zs[2]: the run-time reader after rd moves to 2. */
    after(23, "3");
    after(33, "1");
    after(43, "2");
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
