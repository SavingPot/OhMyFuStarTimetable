package dev.ohmyfustar.app;

interface ITokenCaptureService {
    void destroy() = 16777114;
    void exit() = 1;
    String captureOfficialUrl(int timeoutSeconds) = 2;
}
