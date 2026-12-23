/* simb-defects-7: vpi_control(vpiAssertionEnable) after a clock tick, as the
 * $asserton calls of asserton_gated_clock.sv (IEEE 1800-2009 39.5.2).
 * Companion of asserton_vpi.sv. */
#include "sv_vpi_user.h"
#include <stddef.h>

static void enable(const char* name) {
    vpiHandle assertion = vpi_handle_by_name((PLI_BYTE8*)name, NULL);
    if (!assertion || !vpi_control(vpiAssertionEnable, assertion))
        vpi_printf("enable %s failed\n", name);
}

static PLI_INT32 vpi_enable(PLI_BYTE8* data) {
    (void)data;
    vpiHandle call = vpi_handle(vpiSysTfCall, NULL);
    vpiHandle args = vpi_iterate(vpiArgument, call);
    s_vpi_value value;
    value.format = vpiIntVal;
    vpi_get_value(vpi_scan(args), &value);
    vpi_release_handle(args);
    switch (value.value.integer) {
        case 1:
            enable("tb.a_gate");
            enable("tb.a_closed");
            enable("tb.a_ungated");
            break;
        case 2: enable("tb.a_opened"); break;
        case 3: enable("tb.a_seq"); break;
        case 4: enable("tb.a_neg"); break;
        case 5: enable("tb.a_later"); break;
        default: vpi_printf("unknown group %d\n", (int)value.value.integer); break;
    }
    return 0;
}

static void register_tasks(void) {
    s_vpi_systf_data task = {0};
    task.type = vpiSysTask;
    task.tfname = (PLI_BYTE8*)"$vpi_enable";
    task.calltf = vpi_enable;
    vpi_register_systf(&task);
}

void (*vlog_startup_routines[])(void) = {register_tasks, NULL};
