/* Store 8'h30 into tb.mem[5] with vpiPropagateOff. See quiet_element.sv. */
#include "vpi_user.h"
#include <string.h>

static PLI_INT32 quiet_put(PLI_BYTE8* data) {
    (void)data;
    PLI_INT32 values[1] = {0x30};
    PLI_INT32 index[1] = {5};
    s_vpi_arrayvalue array;
    memset(&array, 0, sizeof(array));
    array.format = vpiIntVal;
    array.flags = vpiPropagateOff;
    array.value.integers = values;
    vpi_put_value_array(vpi_handle_by_name((PLI_BYTE8*)"tb.mem", NULL), &array, index, 1);
    vpi_printf("put level=%d\n", (int)vpi_chk_error(NULL));
    return 0;
}

static void registration(void) {
    s_vpi_systf_data task;
    memset(&task, 0, sizeof(task));
    task.type = vpiSysTask;
    task.tfname = (PLI_BYTE8*)"$quiet_put";
    task.calltf = quiet_put;
    vpi_register_systf(&task);
}

void (*vlog_startup_routines[])(void) = {registration, 0};
