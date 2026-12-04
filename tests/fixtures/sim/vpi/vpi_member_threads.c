#include "sv_vpi_user.h"
#include <stddef.h>

static int starts;

static PLI_INT32 thread_started(p_cb_data data) {
    (void)data;
    ++starts;
    return 0;
}

static PLI_INT32 start(p_cb_data data) {
    (void)data;
    s_cb_data thread = {0};
    thread.reason = cbStartOfThread;
    thread.cb_rtn = thread_started;
    (void)vpi_register_cb(&thread);
    return 0;
}

static PLI_INT32 end(p_cb_data data) {
    (void)data;
    vpi_printf("thread starts: %d\n", starts);
    return 0;
}

static void register_callbacks(void) {
    s_cb_data data = {0};
    data.reason = cbStartOfSimulation;
    data.cb_rtn = start;
    (void)vpi_register_cb(&data);
    data.reason = cbEndOfSimulation;
    data.cb_rtn = end;
    (void)vpi_register_cb(&data);
}

void (*vlog_startup_routines[])(void) = {register_callbacks, NULL};
