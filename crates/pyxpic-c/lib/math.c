/* Biblioteca de C de PyxPic: <math.h>. Escrita en C sobre el float por software (lib/float.c); precision de unos 1e-6 relativo. */
#include <stdint.h>
#include <math.h>

union Bits {
    float f;
    uint32_t u;
};

#define LN2 0.69314718056f
#define PI 3.14159265359f
#define HALF_PI 1.57079632679f
#define TWO_PI 6.28318530718f

double fabs(double x) {
    union Bits b;
    b.f = x;
    b.u &= 0x7FFFFFFFUL;
    return b.f;
}

double floor(double x) {
    float f;
    if (fabs(x) >= 8388608.0f) return x;
    f = (float)(long)x;
    if (f > x) f = f - 1.0f;
    return f;
}

double ceil(double x) {
    float f;
    if (fabs(x) >= 8388608.0f) return x;
    f = (float)(long)x;
    if (f < x) f = f + 1.0f;
    if (f == 0 && x < 0) f = -f;        // ceil(-0.75) es -0.0, como en IEEE y XC8
    return f;
}

double fmod(double x, double y) {
    float q;
    if (y == 0) return 0.0f / 0.0f;
    q = x / y;
    if (fabs(q) >= 2147483000.0f) return x;
    return x - (float)(long)q * y;
}

double sqrt(double x) {
    union Bits b;
    float g;
    uint8_t i;
    if (x < 0) return 0.0f / 0.0f;
    if (x == 0) return 0.0f;
    b.f = x;
    b.u = (b.u >> 1) + 0x1FC00000UL;
    g = b.f;
    for (i = 0; i < 4; i++) g = 0.5f * (g + x / g);
    return g;
}

double exp(double x) {
    union Bits b;
    float k, r, e;
    if (x > 88.7f) return HUGE_VAL;
    if (x < -87.3f) return 0.0f;
    k = floor(x / LN2 + 0.5f);
    r = x - k * LN2;
    e = 1.0f + r * (1.0f + r * 0.5f * (1.0f + r * 0.333333333f * (1.0f + r * 0.25f * (1.0f + r * 0.2f * (1.0f + r * 0.166666667f)))));
    b.u = (uint32_t)((long)k + 127) << 23;
    return e * b.f;
}

double log(double x) {
    union Bits b;
    float m, z, z2, s;
    int e;
    if (x < 0) return 0.0f / 0.0f;
    if (x == 0) return -HUGE_VAL;
    b.f = x;
    e = (int)((b.u >> 23) & 0xFF) - 127;
    b.u = (b.u & 0x7FFFFFUL) | 0x3F800000UL;
    m = b.f;
    if (m > 1.41421356f) {
        m = m * 0.5f;
        e++;
    }
    z = (m - 1.0f) / (m + 1.0f);
    z2 = z * z;
    s = z * (2.0f + z2 * (0.666666667f + z2 * (0.4f + z2 * (0.285714286f + z2 * 0.222222222f))));
    return (float)e * LN2 + s;
}

double log10(double x) { return log(x) * 0.43429448190f; }

double pow(double x, double y) {
    long n;
    float r;
    if (y == 0) return 1.0f;
    if (x == 0) return 0.0f;
    if (x < 0) {
        n = (long)y;
        if ((float)n != y) return 0.0f / 0.0f;
        r = exp(y * log(-x));
        if (n & 1) return -r;
        return r;
    }
    return exp(y * log(x));
}

double sin(double x) {
    float x2;
    x = x - TWO_PI * floor(x / TWO_PI + 0.5f);
    if (x > HALF_PI) x = PI - x;
    else if (x < -HALF_PI) x = -PI - x;
    x2 = x * x;
    return x * (1.0f + x2 * (-0.166666667f + x2 * (0.00833333333f + x2 * (-0.000198412698f + x2 * 0.00000275573192f))));
}

double cos(double x) { return sin(x + HALF_PI); }

double tan(double x) { return sin(x) / cos(x); }

double atan(double x) {
    float a, x2, r;
    uint8_t inv = 0;
    uint8_t neg = 0;
    if (x < 0) { neg = 1; x = -x; }
    if (x > 1.0f) { inv = 1; x = 1.0f / x; }
    x2 = x * x;
    r = x * (0.9998660f + x2 * (-0.3302995f + x2 * (0.1801410f + x2 * (-0.0851330f + x2 * 0.0208351f))));
    a = r;
    if (inv) a = HALF_PI - a;
    if (neg) a = -a;
    return a;
}

double atan2(double y, double x) {
    if (x > 0) return atan(y / x);
    if (x < 0) {
        if (y >= 0) return atan(y / x) + PI;
        return atan(y / x) - PI;
    }
    if (y > 0) return HALF_PI;
    if (y < 0) return -HALF_PI;
    return 0.0f;
}
