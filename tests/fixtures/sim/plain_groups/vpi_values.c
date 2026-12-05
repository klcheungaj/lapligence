/* A net driven in parts seen through VPI: its object type, size and
 * drivers, its value, a value-change callback, and a put that holds until a
 * driver changes. Nothing prints after the put in the same call, so the
 * lines do not depend on when the callback of the put runs. See
 * vpi_values.sv. */
#include "sv_vpi_user.h"
#include <stdio.h>
#include <string.h>

static int level(void) {
    s_vpi_error_info info;
    memset(&info, 0, sizeof info);
    return vpi_chk_error(&info) ? (int)info.level : 0;
}

static PLI_INT32 changed(p_cb_data data) {
    vpi_printf("  change at %d: %s\n", (int)data->time->low, data->value->value.str);
    return 0;
}

static PLI_INT32 slice_check(PLI_BYTE8* data) {
    (void)data;
    vpiHandle bus = vpi_handle_by_name((PLI_BYTE8*)"tb.bus", NULL);
    if (!bus) {
        vpi_printf("no tb.bus\n");
        return 0;
    }
    vpi_printf("tb.bus %s size=%d\n", vpi_get_str(vpiType, bus), (int)vpi_get(vpiSize, bus));
    vpiHandle it = vpi_iterate(vpiDriver, bus);
    int drivers = 0;
    for (vpiHandle item; it && (item = vpi_scan(it));) drivers++;
    vpi_printf("  drivers=%d level=%d\n", drivers, level());
    s_vpi_value value = {vpiHexStrVal, {0}};
    vpi_get_value(bus, &value);
    vpi_printf("  value=%s level=%d\n", value.value.str, level());
    static s_vpi_time time = {vpiSimTime, 0, 0, 0.0};
    static s_vpi_value format = {vpiBinStrVal, {0}};
    s_cb_data callback;
    memset(&callback, 0, sizeof callback);
    callback.reason = cbValueChange;
    callback.cb_rtn = changed;
    callback.obj = bus;
    callback.time = &time;
    callback.value = &format;
    vpi_register_cb(&callback);
    s_vpi_value put = {vpiHexStrVal, {0}};
    put.value.str = (PLI_BYTE8*)"a5";
    vpi_put_value(bus, &put, NULL, vpiNoDelay);
    return 0;
}

static void registration(void) {
    s_vpi_systf_data task;
    memset(&task, 0, sizeof task);
    task.type = vpiSysTask;
    task.tfname = (PLI_BYTE8*)"$slice_check";
    task.calltf = slice_check;
    vpi_register_systf(&task);
}

void (*vlog_startup_routines[])(void) = {registration, 0};
