/* ki_simb_big_arrays_3 vpi_event_elements.sv companion: $elements reaches
 * elements of named event arrays by index, multiple index, name and scan,
 * reads their names, parents, indices and waiting processes, compares
 * them, registers value-change callbacks and triggers elements with
 * vpi_put_value. Portable C11. */
#include "sv_vpi_user.h"
#include <stdio.h>
#include <string.h>

static int level(void)
{
    s_vpi_error_info info;
    return vpi_chk_error(&info) ? (int)info.level : 0;
}

static void name_of(vpiHandle handle, char* text, size_t size)
{
    const char* name = handle ? vpi_get_str(vpiFullName, handle) : NULL;
    snprintf(text, size, "%s", name ? name : "NULL");
}

static void show(const char* label, vpiHandle handle)
{
    int error = level();
    char name[128];
    name_of(handle, name, sizeof name);
    vpi_printf("%s: type=%d %s error=%d\n", label, handle ? (int)vpi_get(vpiType, handle) : 0,
               name, error);
}

static void count(const char* label, vpiHandle iterator)
{
    int error = level();
    int n = 0;
    char first[128] = "NULL", last[128] = "NULL";
    vpiHandle item;
    while (iterator && (item = vpi_scan(iterator))) {
        if (!n) name_of(item, first, sizeof first);
        name_of(item, last, sizeof last);
        ++n;
    }
    vpi_printf("%s: %d first=%s last=%s error=%d\n", label, n, first, last, error);
}

static PLI_INT32 changed(p_cb_data data)
{
    char name[128];
    name_of(data->obj, name, sizeof name);
    vpi_printf("  callback on %s\n", name);
    return 0;
}

static void watch(vpiHandle handle)
{
    s_cb_data cb;
    s_vpi_time time;
    s_vpi_value value;
    memset(&cb, 0, sizeof cb);
    time.type = vpiSuppressTime;
    value.format = vpiSuppressVal;
    cb.reason = cbValueChange;
    cb.cb_rtn = changed;
    cb.obj = handle;
    cb.time = &time;
    cb.value = &value;
    vpi_printf("callback registered: %d\n", vpi_register_cb(&cb) != NULL);
}

static PLI_INT32 elements(PLI_BYTE8* data)
{
    (void)data;
    vpiHandle sm = vpi_handle_by_name((PLI_BYTE8*)"tb.sm", NULL);
    vpiHandle big = vpi_handle_by_name((PLI_BYTE8*)"tb.big", NULL);
    vpiHandle grid = vpi_handle_by_name((PLI_BYTE8*)"tb.grid", NULL);
    vpiHandle be = vpi_handle_by_name((PLI_BYTE8*)"tb.blk.be", NULL);
    PLI_INT32 corner[2] = {2, 1999};
    PLI_INT32 outside[2] = {3, 0};
    vpi_printf("sizes: sm=%d big=%d grid=%d be=%d\n", (int)vpi_get(vpiSize, sm),
               (int)vpi_get(vpiSize, big), (int)vpi_get(vpiSize, grid), (int)vpi_get(vpiSize, be));
    vpiHandle g = vpi_handle_by_multi_index(grid, 2, corner);
    show("grid by multi index", g);
    vpiHandle gn = vpi_handle_by_name((PLI_BYTE8*)"tb.grid[2][1999]", NULL);
    show("grid by name", gn);
    vpi_printf("same element: %d\n", (int)vpi_compare_objects(g, gn));
    vpi_printf("element name: %s array member: %d size error: ", vpi_get_str(vpiName, g),
               (int)vpi_get(vpiArrayMember, g));
    (void)vpi_get(vpiSize, g);
    vpi_printf("%d\n", level());
    show("grid parent", vpi_handle(vpiParent, g));
    count("grid element indices", vpi_iterate(vpiIndex, g));
    count("grid waiting", vpi_iterate(vpiWaitingProcesses, g));
    count("grid elements", vpi_iterate(vpiNamedEvent, grid));
    count("big elements", vpi_iterate(vpiNamedEvent, big));
    count("be elements", vpi_iterate(vpiNamedEvent, be));
    count("sm elements", vpi_iterate(vpiNamedEvent, sm));
    show("sm[4]", vpi_handle_by_index(sm, 4));
    show("sm[0]", vpi_handle_by_index(sm, 0));
    show("big[5000] by name", vpi_handle_by_name((PLI_BYTE8*)"tb.big[5000]", NULL));
    show("grid[3][0]", vpi_handle_by_multi_index(grid, 2, outside));
    show("grid[1] by index", vpi_handle_by_index(grid, 1));
    show("be[3] in blk", vpi_handle_by_name((PLI_BYTE8*)"be[3]",
                                            vpi_handle_by_name((PLI_BYTE8*)"tb.blk", NULL)));
    show("scope of be[0]", vpi_handle(vpiScope, vpi_handle_by_index(be, 0)));
    vpiHandle b5 = vpi_handle_by_index(big, 5);
    vpiHandle b6 = vpi_handle_by_index(big, 6);
    show("index of big[5]", vpi_handle(vpiIndex, b5));
    vpi_printf("big[5] vs big[6]: %d\n", (int)vpi_compare_objects(b5, b6));
    count("big[5] waiting", vpi_iterate(vpiWaitingProcesses, b5));
    count("big[7] waiting", vpi_iterate(vpiWaitingProcesses, vpi_handle_by_index(big, 7)));
    watch(b5);
    watch(g);
    watch(vpi_handle_by_index(be, 4999));
    watch(vpi_handle_by_index(sm, 4));
    vpi_put_value(b5, NULL, NULL, vpiNoDelay);
    vpi_printf("put big[5]: %d\n", level());
    vpi_put_value(vpi_handle_by_index(sm, 4), NULL, NULL, vpiNoDelay);
    vpi_printf("put sm[4]: %d\n", level());
    s_vpi_value value;
    value.format = vpiIntVal;
    vpi_get_value(b5, &value);
    vpi_printf("value of big[5]: %d\n", level());
    return 0;
}

static void startup(void)
{
    s_vpi_systf_data task;
    memset(&task, 0, sizeof(task));
    task.type = vpiSysTask;
    task.tfname = (PLI_BYTE8*)"$elements";
    task.calltf = elements;
    vpi_register_systf(&task);
}

void (*vlog_startup_routines[])(void) = {startup, NULL};
