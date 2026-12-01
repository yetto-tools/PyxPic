/* <math.h> de PyxPic: float de 32 bits por software (double es lo mismo). Es lento y grande: usa solo lo que necesites. */
#ifndef _MATH_H_
#define _MATH_H_

#define M_PI 3.14159265358979f
#define M_PI_2 1.57079632679490f
#define M_E 2.71828182845905f
#define HUGE_VAL (1.0f / 0.0f)

double fabs(double x);
double floor(double x);
double ceil(double x);
double fmod(double x, double y);
double sqrt(double x);
double exp(double x);
double log(double x);
double log10(double x);
double pow(double x, double y);
double sin(double x);
double cos(double x);
double tan(double x);
double atan(double x);
double atan2(double y, double x);

#endif
