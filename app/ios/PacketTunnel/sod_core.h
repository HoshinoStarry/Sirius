#ifndef SOD_CORE_H
#define SOD_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef void (*sod_packet_write_cb)(const uint8_t *data, size_t len, void *ctx);

int32_t sod_init(const char *data_dir);
int32_t sod_start_server(void);
int32_t sod_stop_server(void);

int32_t sod_vpn_start_fd(int32_t tun_fd);
int32_t sod_vpn_start_callback(sod_packet_write_cb write_cb, void *ctx);
int32_t sod_vpn_push_packet(const uint8_t *data, size_t len);
int32_t sod_vpn_start_proxy(void);
int32_t sod_vpn_stop(void);

int32_t sod_sync_assets(void);
char *sod_get_status_json(void);
char *sod_get_logs_json(uint64_t since_id);
char *sod_last_error(void);
void sod_free_string(char *ptr);

#ifdef __cplusplus
}
#endif

#endif /* SOD_CORE_H */
