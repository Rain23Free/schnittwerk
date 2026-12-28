// Small OpenFX effect that only exists to test the plugin host: gain per channel, a choice,
// a button that sets values, access to neighbouring pictures, threads, and a crash on request.
#include "ofxCore.h"
#include "ofxImageEffect.h"
#include "ofxMemory.h"
#include "ofxMultiThread.h"
#include "ofxMessage.h"
#include "ofxParam.h"
#include <string.h>
#include <math.h>
static OfxHost *H; static OfxPropertySuiteV1 *P; static OfxImageEffectSuiteV1 *E; static OfxParameterSuiteV1 *A; static OfxMultiThreadSuiteV1 *T; static OfxMessageSuiteV1 *M;
typedef struct { float *s, *d, *n; int w, h; double g[4]; int inv; } Job;
static void rows(unsigned i, unsigned n, void *a) {
  Job *j = (Job*)a; int y0 = j->h * i / n, y1 = j->h * (i + 1) / n;
  for (int y = y0; y < y1; y++) for (int x = 0; x < j->w * 4; x++) {
    size_t k = (size_t)y * j->w * 4 + x; float v = j->s[k];
    if (j->n) v = 0.5f * (v + j->n[k]);
    if (x % 4 < 3) { v = (float)(v * j->g[x % 4]); if (j->inv) v = 1 - v; if (y < 10) v = 0; }
    j->d[k] = v; }
}
static void def(OfxParamSetHandle s, const char *ty, const char *n, const char *l, OfxPropertySetHandle *p) { A->paramDefine(s, ty, n, p); P->propSetString(*p, kOfxPropLabel, 0, l); }
static float *img(OfxImageClipHandle c, double t, OfxPropertySetHandle *i, int *b) { void *d = 0; if (E->clipGetImage(c, t, 0, i) != kOfxStatOK) return 0; P->propGetPointer(*i, kOfxImagePropData, 0, &d); P->propGetIntN(*i, kOfxImagePropBounds, 4, b); return (float*)d; }
static OfxStatus mainEntry(const char *act, const void *hnd, OfxPropertySetHandle in, OfxPropertySetHandle out) {
  OfxImageEffectHandle e = (OfxImageEffectHandle)hnd; OfxPropertySetHandle p; OfxParamSetHandle s; OfxParamHandle h;
  if (!strcmp(act, kOfxActionLoad)) {
    P = (OfxPropertySuiteV1*)H->fetchSuite(H->host, kOfxPropertySuite, 1); E = (OfxImageEffectSuiteV1*)H->fetchSuite(H->host, kOfxImageEffectSuite, 1);
    A = (OfxParameterSuiteV1*)H->fetchSuite(H->host, kOfxParameterSuite, 1); T = (OfxMultiThreadSuiteV1*)H->fetchSuite(H->host, kOfxMultiThreadSuite, 1); M = (OfxMessageSuiteV1*)H->fetchSuite(H->host, kOfxMessageSuite, 1);
    return P && E && A && T && M ? kOfxStatOK : kOfxStatErrMissingHostFeature; }
  if (!strcmp(act, kOfxActionDescribe)) { E->getPropertySet(e, &p); P->propSetString(p, kOfxPropLabel, 0, "Probe"); P->propSetString(p, kOfxImageEffectPluginPropGrouping, 0, "Test");
    P->propSetString(p, kOfxImageEffectPropSupportedContexts, 0, kOfxImageEffectContextFilter); P->propSetString(p, kOfxImageEffectPropSupportedPixelDepths, 0, kOfxBitDepthFloat); P->propSetInt(p, kOfxImageEffectPropTemporalClipAccess, 0, 1); return kOfxStatOK; }
  if (!strcmp(act, kOfxImageEffectActionDescribeInContext)) {
    E->clipDefine(e, "Output", &p); P->propSetString(p, kOfxImageEffectPropSupportedComponents, 0, kOfxImageComponentRGBA);
    E->clipDefine(e, "Source", &p); P->propSetString(p, kOfxImageEffectPropSupportedComponents, 0, kOfxImageComponentRGBA); P->propSetInt(p, kOfxImageEffectPropTemporalClipAccess, 0, 1);
    E->getParamSet(e, &s); def(s, kOfxParamTypeGroup, "grp", "Farbe", &p); def(s, kOfxParamTypeRGB, "gain", "Verst\xc3\xa4rkung", &p); P->propSetString(p, kOfxParamPropParent, 0, "grp"); { double one[3] = {1, 1, 1}, two[3] = {4, 4, 4}; P->propSetDoubleN(p, kOfxParamPropDefault, 3, one); P->propSetDoubleN(p, kOfxParamPropMax, 3, two); }
    def(s, kOfxParamTypeDouble, "master", "Gesamt", &p); P->propSetDouble(p, kOfxParamPropDefault, 0, 1.0); P->propSetDouble(p, kOfxParamPropDisplayMin, 0, 0.0); P->propSetDouble(p, kOfxParamPropDisplayMax, 0, 2.0);
    def(s, kOfxParamTypeChoice, "mode", "Art", &p); P->propSetString(p, kOfxParamPropChoiceOption, 0, "Normal"); P->propSetString(p, kOfxParamPropChoiceOption, 1, "Negativ"); P->propSetString(p, kOfxParamPropChoiceOption, 2, "Absturz");
    def(s, kOfxParamTypeBoolean, "blend", "Mit n\xc3\xa4""chstem Bild mischen", &p); P->propSetInt(p, kOfxParamPropDefault, 0, 0);
    def(s, kOfxParamTypePushButton, "half", "Halbieren", &p); def(s, kOfxParamTypePushButton, "look", "Bild ansehen", &p); def(s, kOfxParamTypeString, "note", "Notiz", &p); P->propSetString(p, kOfxParamPropDefault, 0, "leer"); return kOfxStatOK; }
  if (!strcmp(act, kOfxActionInstanceChanged)) { char *n; P->propGetString(in, kOfxPropName, 0, &n);
    if (!strcmp(n, "half")) { E->getParamSet(e, &s); A->paramGetHandle(s, "master", &h, 0); double v; A->paramGetValue(h, &v); A->paramSetValue(h, v * 0.5); A->paramGetHandle(s, "gain", &h, 0); A->paramSetValue(h, 0.25, 0.5, 0.75); A->paramGetHandle(s, "note", &h, 0); A->paramSetValue(h, "halbiert"); M->message(e, kOfxMessageMessage, "x", "Wert %s %d %.1f", "neu", 7, 2.5); }
    if (!strcmp(n, "look")) { OfxImageClipHandle cs; OfxPropertySetHandle is = 0; int b[4]; double t, g = -1; P->propGetDouble(in, kOfxPropTime, 0, &t); E->clipGetHandle(e, "Source", &cs, 0); float *d = img(cs, t, &is, b);
      if (d) g = d[((size_t)(b[3] / 2) * b[2] + b[2] / 2) * 4 + 1]; if (is) E->clipReleaseImage(is); E->getParamSet(e, &s); A->paramGetHandle(s, "master", &h, 0); A->paramSetValue(h, g); }
    return kOfxStatOK; }
  if (!strcmp(act, kOfxImageEffectActionGetFramesNeeded)) { double t, r[2]; int b; P->propGetDouble(in, kOfxPropTime, 0, &t); E->getParamSet(e, &s); A->paramGetHandle(s, "blend", &h, 0); A->paramGetValueAtTime(h, t, &b); r[0] = t; r[1] = b ? t + 1 : t; P->propSetDoubleN(out, "OfxImageClipPropFrameRange_Source", 2, r); return kOfxStatOK; }
  if (!strcmp(act, kOfxImageEffectActionRender)) { double t, m; int mode, b, bb[4]; Job j; OfxImageClipHandle cs, co; OfxPropertySetHandle is = 0, io = 0, in2 = 0; unsigned n;
    P->propGetDouble(in, kOfxPropTime, 0, &t); E->getParamSet(e, &s); A->paramGetHandle(s, "gain", &h, 0); A->paramGetValueAtTime(h, t, &j.g[0], &j.g[1], &j.g[2]);
    A->paramGetHandle(s, "master", &h, 0); A->paramGetValueAtTime(h, t, &m); for (int i = 0; i < 3; i++) j.g[i] *= m;
    A->paramGetHandle(s, "mode", &h, 0); A->paramGetValue(h, &mode); if (mode == 2) *(volatile int*)0 = 1; j.inv = mode == 1; A->paramGetHandle(s, "blend", &h, 0); A->paramGetValue(h, &b);
    E->clipGetHandle(e, "Source", &cs, 0); E->clipGetHandle(e, "Output", &co, 0); j.s = img(cs, t, &is, bb); j.d = img(co, t, &io, bb); j.w = bb[2] - bb[0]; j.h = bb[3] - bb[1]; j.n = b ? img(cs, t + 1, &in2, bb) : 0;
    if (!j.s || !j.d) return kOfxStatFailed; T->multiThreadNumCPUs(&n); T->multiThread(rows, n, &j); E->clipReleaseImage(is); E->clipReleaseImage(io); if (in2) E->clipReleaseImage(in2); return kOfxStatOK; }
  return kOfxStatReplyDefault;
}
static void setHost(OfxHost *h) { H = h; }
static OfxPlugin plug = { kOfxImageEffectPluginApi, 1, "test.schnittwerk.probe", 1, 0, setHost, mainEntry };
OfxExport OfxPlugin *OfxGetPlugin(int i) { return i == 0 ? &plug : 0; }
OfxExport int OfxGetNumberOfPlugins(void) { return 1; }
