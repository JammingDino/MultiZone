// The few C library types BoringSSL's headers name, as 64-bit Windows has them,
// for `check:windows` on a computer without Microsoft's headers. Only their
// shape matters: the Rust bindings are written from them and never linked.
#pragma once
typedef long long time_t;
struct tm {
  int tm_sec, tm_min, tm_hour, tm_mday, tm_mon, tm_year, tm_wday, tm_yday, tm_isdst;
};
