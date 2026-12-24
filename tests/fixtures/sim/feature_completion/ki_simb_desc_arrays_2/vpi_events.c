/* ki_simb_desc_arrays_2 vpi_events.sv companion: $events reads the type and
 * size of tb.ev and the type and name of its last element, then triggers
 * that element with vpi_put_value. Portable C11. */
#include "vpi_user.h"
#include <string.h>

static PLI_INT32 events(PLI_BYTE8* data)
{
    (void)data;
    vpiHandle array = vpi_handle_by_name((PLI_BYTE8*)"tb.ev", NULL);
    vpi_printf("tb.ev type=%d size=%d\n", (int)vpi_get(vpiType, array),
               (int)vpi_get(vpiSize, array));
    vpiHandle last = vpi_handle_by_index(array, 4999);
    vpi_printf("element type=%d name=%s\n", (int)vpi_get(vpiType, last),
               vpi_get_str(vpiName, last));
    s_vpi_value value;
    memset(&value, 0, sizeof(value));
    value.format = vpiSuppressVal;
    vpi_put_value(last, &value, NULL, vpiNoDelay);
    return 0;
}

static void startup(void)
{
    s_vpi_systf_data task;
    memset(&task, 0, sizeof(task));
    task.type = vpiSysTask;
    task.tfname = (PLI_BYTE8*)"$events";
    task.calltf = events;
    vpi_register_systf(&task);
}

void (*vlog_startup_routines[])(void) = {startup, NULL};
