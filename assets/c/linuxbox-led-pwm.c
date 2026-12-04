/* LinuxBox low-CPU C99 GPIO PWM helper using standard <linux/gpio.h> ABI.
 * Protocol on stdin:
 *   SET <freq_hz> /dev/gpiochipN:<line>:<duty> ...
 *   CLEAR
 */
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <fcntl.h>
#include <linux/gpio.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <time.h>
#include <unistd.h>

#define MAX_PWM_PINS 8

typedef struct {
    char chip[48];
    unsigned int line;
    int duty;
    int hfd;
} pwm_pin_t;

typedef struct {
    double freq_hz;
    long period_ns;
    int count;
    pwm_pin_t pins[MAX_PWM_PINS];
} pwm_cfg_t;

static volatile sig_atomic_t g_stop = 0;
static pthread_mutex_t g_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t g_wake_cond;
static pthread_cond_t g_done_cond = PTHREAD_COND_INITIALIZER;
static pwm_cfg_t g_pending;
static unsigned long g_pending_seq = 0;
static unsigned long g_applied_seq = 0;

static void on_signal(int sig) {
    (void)sig;
    g_stop = 1;
}

static void add_ns(struct timespec *out, const struct timespec *base, long delta_ns) {
    long long ns = (long long)base->tv_nsec + delta_ns;
    out->tv_sec = base->tv_sec + (time_t)(ns / 1000000000LL);
    out->tv_nsec = (long)(ns % 1000000000LL);
    if (out->tv_nsec < 0) {
        out->tv_sec -= 1;
        out->tv_nsec += 1000000000L;
    }
}

static void release_pin_hiz(const pwm_pin_t *pin) {
    int cfd, in_fd;
    struct gpiohandle_request req;

    if (pin->hfd >= 0) {
        close(pin->hfd);
    }
    cfd = open(pin->chip, O_RDONLY);
    if (cfd < 0) {
        return;
    }
    memset(&req, 0, sizeof(req));
    req.lineoffsets[0] = pin->line;
    req.flags = GPIOHANDLE_REQUEST_INPUT;
    snprintf(req.consumer_label, sizeof(req.consumer_label), "linuxbox-led-hiz");
    req.lines = 1;
    if (ioctl(cfd, GPIO_GET_LINEHANDLE_IOCTL, &req) == 0 && req.fd >= 0) {
        in_fd = req.fd;
        close(in_fd);
    }
    close(cfd);
}

static void close_active_pins(pwm_cfg_t *cfg) {
    for (int i = 0; i < cfg->count; i++) {
        release_pin_hiz(&cfg->pins[i]);
        cfg->pins[i].hfd = -1;
    }
    cfg->count = 0;
}

static int cmp_pin_duty(const void *a, const void *b) {
    const pwm_pin_t *pa = (const pwm_pin_t *)a;
    const pwm_pin_t *pb = (const pwm_pin_t *)b;
    return (pa->duty > pb->duty) - (pa->duty < pb->duty);
}

static int same_pin_in_cfg(const pwm_cfg_t *cfg, const pwm_pin_t *pin) {
    for (int i = 0; i < cfg->count; i++) {
        if (cfg->pins[i].line == pin->line && strcmp(cfg->pins[i].chip, pin->chip) == 0) {
            return 1;
        }
    }
    return 0;
}

static void open_active_pins(pwm_cfg_t *active, const pwm_cfg_t *next_cfg) {
    for (int i = 0; i < active->count; i++) {
        if (same_pin_in_cfg(next_cfg, &active->pins[i])) {
            if (active->pins[i].hfd >= 0) {
                close(active->pins[i].hfd);
            }
        } else {
            release_pin_hiz(&active->pins[i]);
        }
        active->pins[i].hfd = -1;
    }
    active->count = 0;
    active->freq_hz = next_cfg->freq_hz;
    active->period_ns = next_cfg->period_ns;
    for (int i = 0; i < next_cfg->count; i++) {
        pwm_pin_t p = next_cfg->pins[i];
        int cfd = open(p.chip, O_RDONLY);
        struct gpiohandle_request req;
        if (cfd < 0) {
            continue;
        }
        memset(&req, 0, sizeof(req));
        req.lineoffsets[0] = p.line;
        req.flags = GPIOHANDLE_REQUEST_OUTPUT;
        req.default_values[0] = 1;
        snprintf(req.consumer_label, sizeof(req.consumer_label), "linuxbox-led-pwm");
        req.lines = 1;
        if (ioctl(cfd, GPIO_GET_LINEHANDLE_IOCTL, &req) == 0 && req.fd >= 0) {
            p.hfd = req.fd;
            active->pins[active->count++] = p;
        }
        close(cfd);
    }
    if (active->count > 1) {
        qsort(active->pins, (size_t)active->count, sizeof(pwm_pin_t), cmp_pin_duty);
    }
}

static void set_pin_val(int hfd, uint8_t val) {
    struct gpiohandle_data data;
    memset(&data, 0, sizeof(data));
    data.values[0] = val;
    (void)ioctl(hfd, GPIOHANDLE_SET_LINE_VALUES_IOCTL, &data);
}

static void *pwm_worker(void *arg) {
    (void)arg;
    pwm_cfg_t active;
    memset(&active, 0, sizeof(active));
    for (int i = 0; i < MAX_PWM_PINS; i++) {
        active.pins[i].hfd = -1;
    }

    pthread_mutex_lock(&g_lock);
    for (;;) {
        while (!g_stop && (g_pending_seq != g_applied_seq || active.count == 0)) {
            if (g_pending_seq != g_applied_seq) {
                pwm_cfg_t next_cfg = g_pending;
                unsigned long seq = g_pending_seq;
                pthread_mutex_unlock(&g_lock);
                open_active_pins(&active, &next_cfg);
                pthread_mutex_lock(&g_lock);
                g_applied_seq = seq;
                pthread_cond_broadcast(&g_done_cond);
                continue;
            }
            pthread_cond_wait(&g_wake_cond, &g_lock);
        }
        if (g_stop) {
            break;
        }

        struct timespec t0, target;
        long period_ns = active.period_ns;
        int n = active.count;
        pthread_mutex_unlock(&g_lock);

        clock_gettime(CLOCK_MONOTONIC, &t0);
        for (int i = 0; i < n; i++) {
            set_pin_val(active.pins[i].hfd, 1);
        }

        pthread_mutex_lock(&g_lock);
        int aborted = 0;
        int i = 0;
        while (i < n && !g_stop && g_pending_seq == g_applied_seq) {
            int d = active.pins[i].duty;
            long off_ns = (long)(((double)period_ns) * ((double)d / 100.0));
            add_ns(&target, &t0, off_ns);
            while (!g_stop && g_pending_seq == g_applied_seq) {
                int rc = pthread_cond_timedwait(&g_wake_cond, &g_lock, &target);
                if (rc == ETIMEDOUT) {
                    break;
                }
            }
            if (g_stop || g_pending_seq != g_applied_seq) {
                aborted = 1;
                break;
            }
            int end_i = i;
            while (end_i < n && active.pins[end_i].duty == d) {
                set_pin_val(active.pins[end_i].hfd, 0);
                end_i++;
            }
            i = end_i;
        }
        if (!aborted && !g_stop && g_pending_seq == g_applied_seq) {
            add_ns(&target, &t0, period_ns);
            while (!g_stop && g_pending_seq == g_applied_seq) {
                int rc = pthread_cond_timedwait(&g_wake_cond, &g_lock, &target);
                if (rc == ETIMEDOUT) {
                    break;
                }
            }
        }
    }
    pthread_cond_broadcast(&g_done_cond);
    pthread_mutex_unlock(&g_lock);
    close_active_pins(&active);
    return NULL;
}

static void apply_command_line(char *line) {
    pwm_cfg_t next_cfg;
    memset(&next_cfg, 0, sizeof(next_cfg));
    for (int i = 0; i < MAX_PWM_PINS; i++) {
        next_cfg.pins[i].hfd = -1;
    }
    next_cfg.freq_hz = 60.0;
    next_cfg.period_ns = 16666667L;

    char *saveptr = NULL;
    char *cmd = strtok_r(line, " \t\r\n", &saveptr);
    if (!cmd) {
        return;
    }
    if (strcmp(cmd, "CLEAR") == 0) {
        next_cfg.count = 0;
    } else if (strcmp(cmd, "SET") == 0) {
        char *freq_tok = strtok_r(NULL, " \t\r\n", &saveptr);
        if (freq_tok) {
            double f = strtod(freq_tok, NULL);
            if (f < 20.0) f = 20.0;
            if (f > 200.0) f = 200.0;
            next_cfg.freq_hz = f;
            next_cfg.period_ns = (long)(1000000000.0 / f);
        }
        char *tok;
        while (next_cfg.count < MAX_PWM_PINS && (tok = strtok_r(NULL, " \t\r\n", &saveptr)) != NULL) {
            char chip[48];
            unsigned int pin_line = 0;
            int duty = 0;
            if (sscanf(tok, "%47[^:]:%u:%d", chip, &pin_line, &duty) == 3) {
                if (strncmp(chip, "/dev/gpiochip", 13) == 0 && pin_line < 32 && duty >= 1 && duty <= 99) {
                    pwm_pin_t *dst = &next_cfg.pins[next_cfg.count++];
                    snprintf(dst->chip, sizeof(dst->chip), "%s", chip);
                    dst->line = pin_line;
                    dst->duty = duty;
                    dst->hfd = -1;
                }
            }
        }
    } else {
        return;
    }

    pthread_mutex_lock(&g_lock);
    g_pending = next_cfg;
    g_pending_seq++;
    unsigned long target_seq = g_pending_seq;
    pthread_cond_broadcast(&g_wake_cond);
    while (!g_stop && g_applied_seq < target_seq) {
        pthread_cond_wait(&g_done_cond, &g_lock);
    }
    int stopped = g_stop;
    pthread_mutex_unlock(&g_lock);
    if (stopped) {
        return;
    }

    printf("OK\n");
    fflush(stdout);
}

int main(void) {
    struct sigaction sa;
    memset(&sa, 0, sizeof(sa));
    sa.sa_handler = on_signal;
    sigaction(SIGTERM, &sa, NULL);
    sigaction(SIGINT, &sa, NULL);

    pthread_condattr_t cattr;
    pthread_condattr_init(&cattr);
    pthread_condattr_setclock(&cattr, CLOCK_MONOTONIC);
    pthread_cond_init(&g_wake_cond, &cattr);
    pthread_condattr_destroy(&cattr);

    pthread_t th;
    if (pthread_create(&th, NULL, pwm_worker, NULL) != 0) {
        return 1;
    }

    char buf[1024];
    size_t used = 0;
    while (!g_stop) {
        struct pollfd pfd = { .fd = STDIN_FILENO, .events = POLLIN };
        int prc = poll(&pfd, 1, 250);
        if (prc < 0) {
            if (errno == EINTR) {
                continue;
            }
            break;
        }
        if (prc == 0) {
            continue;
        }
        if (pfd.revents & (POLLIN | POLLHUP)) {
            ssize_t nread = read(STDIN_FILENO, buf + used, sizeof(buf) - 1 - used);
            if (nread <= 0) {
                if (nread < 0 && errno == EINTR) {
                    continue;
                }
                break;
            }
            used += (size_t)nread;
            buf[used] = '\0';
            char *start = buf;
            char *nl;
            while ((nl = strchr(start, '\n')) != NULL) {
                *nl = '\0';
                apply_command_line(start);
                start = nl + 1;
            }
            size_t rem = used - (size_t)(start - buf);
            if (rem > 0 && start != buf) {
                memmove(buf, start, rem);
            }
            used = rem;
            if (used >= sizeof(buf) - 1) {
                used = 0;
            }
        }
    }

    g_stop = 1;
    pthread_mutex_lock(&g_lock);
    pthread_cond_broadcast(&g_wake_cond);
    pthread_cond_broadcast(&g_done_cond);
    pthread_mutex_unlock(&g_lock);
    pthread_join(th, NULL);
    pthread_cond_destroy(&g_wake_cond);
    pthread_cond_destroy(&g_done_cond);
    return 0;
}
