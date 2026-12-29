/* simb-change-narrow narrow_vpi.sv companion: $watch_s registers a
 * value-change callback on tb.s. Portable C11. */
#include "vpi_user.h"
#include <string.h>

static PLI_INT32 changed(p_cb_data data)
{
    vpi_printf("%u vpi s=%d\n", data->time->low, (int)data->value->value.integer);
    return 0;
}

static PLI_INT32 watch_s(PLI_BYTE8* user)
{
    static s_vpi_time time;
    static s_vpi_value value;
    s_cb_data data;
    (void)user;
    memset(&data, 0, sizeof(data));
    time.type = vpiSimTime;
    value.format = vpiIntVal;
    data.reason = cbValueChange;
    data.cb_rtn = changed;
    data.obj = vpi_handle_by_name((PLI_BYTE8*)"tb.s", NULL);
    data.time = &time;
    data.value = &value;
    vpi_register_cb(&data);
    return 0;
}

static void register_all(void)
{
    s_vpi_systf_data task;
    memset(&task, 0, sizeof(task));
    task.type = vpiSysTask;
    task.tfname = (PLI_BYTE8*)"$watch_s";
    task.calltf = watch_s;
    vpi_register_systf(&task);
}

void (*vlog_startup_routines[])(void) = {register_all, NULL};
