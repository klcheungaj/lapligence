/* ki_simb_desc_arrays vpi_cells.sv companion: $walk reads the size of
 * tb.big and tb.few, reads and writes elements by index and iterates the
 * elements, printing each one that is not empty. Portable C11. */
#include "vpi_user.h"
#include <string.h>

static const char* text(vpiHandle element)
{
    static s_vpi_value value;
    memset(&value, 0, sizeof(value));
    value.format = vpiStringVal;
    vpi_get_value(element, &value);
    return value.value.str ? value.value.str : "(null)";
}

static void put(vpiHandle array, PLI_INT32 index, const char* string)
{
    s_vpi_value value;
    memset(&value, 0, sizeof(value));
    value.format = vpiStringVal;
    value.value.str = (PLI_BYTE8*)string;
    vpi_put_value(vpi_handle_by_index(array, index), &value, NULL, vpiNoDelay);
}

static void walk_array(const char* name, PLI_INT32 first, PLI_INT32 last)
{
    vpiHandle array = vpi_handle_by_name((PLI_BYTE8*)name, NULL);
    /* "The string buffer used by vpi_get_value() is overwritten with each
     * call" (38.15): one value per vpi_printf. */
    vpi_printf("%s size=%d [%d]=\"%s\"", name, (int)vpi_get(vpiSize, array), (int)first,
               text(vpi_handle_by_index(array, first)));
    vpi_printf(" [%d]=\"%s\"\n", (int)last, text(vpi_handle_by_index(array, last)));
    vpiHandle elements = vpi_iterate(vpiReg, array);
    int count = 0;
    int shown = 0;
    vpiHandle element;
    while (elements && (element = vpi_scan(elements)) != NULL) {
        const char* value = text(element);
        if (value[0]) {
            vpi_printf("%s element %d \"%s\"\n", name, count, value);
            ++shown;
        }
        ++count;
    }
    vpi_printf("%s iterated %d, %d not empty\n", name, count, shown);
}

static PLI_INT32 walk(PLI_BYTE8* data)
{
    (void)data;
    walk_array("tb.big", 10, 4999);
    walk_array("tb.few", 1, 2);
    put(vpi_handle_by_name((PLI_BYTE8*)"tb.big", NULL), 20, "put");
    put(vpi_handle_by_name((PLI_BYTE8*)"tb.few", NULL), 2, "two");
    return 0;
}

static void startup(void)
{
    s_vpi_systf_data task;
    memset(&task, 0, sizeof(task));
    task.type = vpiSysTask;
    task.tfname = (PLI_BYTE8*)"$walk";
    task.calltf = walk;
    vpi_register_systf(&task);
}

void (*vlog_startup_routines[])(void) = {startup, NULL};
