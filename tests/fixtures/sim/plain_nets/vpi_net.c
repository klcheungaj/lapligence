/* A net with one continuous driver seen through VPI: its object type, net
 * type, drivers, loads and value, and a put that holds until its driver
 * changes. See vpi_net.sv. */
#include "sv_vpi_user.h"
#include <stdio.h>
#include <string.h>

static int level(void) {
    s_vpi_error_info info;
    memset(&info, 0, sizeof info);
    return vpi_chk_error(&info) ? (int)info.level : 0;
}

static void list(vpiHandle net, int relation, const char* label) {
    vpiHandle it = vpi_iterate(relation, net);
    int error = level();
    vpi_printf("  %s level=%d:", label, error);
    for (vpiHandle item; it && (item = vpi_scan(it));)
        vpi_printf(" %s@%d", vpi_get_str(vpiType, item), (int)vpi_get(vpiLineNo, item));
    vpi_printf("\n");
}

static PLI_INT32 plain_check(PLI_BYTE8* data) {
    (void)data;
    vpiHandle w = vpi_handle_by_name((PLI_BYTE8*)"tb.w", NULL);
    if (!w) {
        vpi_printf("no tb.w\n");
        return 0;
    }
    vpi_printf("tb.w %s nettype=%d size=%d\n", vpi_get_str(vpiType, w),
               (int)vpi_get(vpiNetType, w), (int)vpi_get(vpiSize, w));
    list(w, vpiDriver, "vpiDriver");
    list(w, vpiLoad, "vpiLoad");
    s_vpi_value value = {vpiBinStrVal, {0}};
    vpi_get_value(w, &value);
    vpi_printf("  value=%s level=%d\n", value.value.str, level());
    s_vpi_value zero = {vpiScalarVal, {0}};
    zero.value.scalar = vpi0;
    vpi_put_value(w, &zero, NULL, vpiNoDelay);
    vpi_get_value(w, &value);
    vpi_printf("  put value=%s level=%d\n", value.value.str, level());
    return 0;
}

static void registration(void) {
    s_vpi_systf_data task;
    memset(&task, 0, sizeof task);
    task.type = vpiSysTask;
    task.tfname = (PLI_BYTE8*)"$plain_check";
    task.calltf = plain_check;
    vpi_register_systf(&task);
}

void (*vlog_startup_routines[])(void) = {registration, 0};
