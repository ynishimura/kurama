// Asks the owner of this Mac with Touch ID, an Apple Watch or the login
// password: the system's own dialog, which no process can answer.

#import <CoreGraphics/CoreGraphics.h>
#import <LocalAuthentication/LocalAuthentication.h>
#import <Security/AuthSession.h>

// `answer_of` in device_owner.rs reads them.
enum { AGREED, REFUSED, TIMED_OUT, NO_SCREEN, LOCKED, NO_PASSWORD, NOT_SHOWN };

// AGREED when the session has the screen, which another user can have taken, and
// it is not locked.
static int look_at_the_screen(void) {
    SecuritySessionId session;
    SessionAttributeBits attributes = 0;
    if (SessionGetInfo(callerSecuritySession, &session, &attributes) != errSecSuccess ||
        !(attributes & sessionHasGraphicAccess)) {
        return NO_SCREEN;
    }
    NSDictionary *screen = CFBridgingRelease(CGSessionCopyCurrentDictionary());
    if (![screen[(__bridge NSString *)kCGSessionOnConsoleKey] boolValue]) {
        return NO_SCREEN;
    }
    return [screen[@"CGSSessionScreenIsLocked"] boolValue] ? LOCKED : AGREED;
}

int kurama_ask_device_owner(const char *question, unsigned int seconds) {
    @autoreleasepool {
        int screen = look_at_the_screen();
        if (screen != AGREED) {
            return screen;
        }
        LAContext *context = [[LAContext alloc] init];
        NSError *error = nil;
        if (![context canEvaluatePolicy:LAPolicyDeviceOwnerAuthentication error:&error]) {
            return error.code == LAErrorPasscodeNotSet ? NO_PASSWORD : NOT_SHOWN;
        }
        __block int answer = NOT_SHOWN;
        dispatch_semaphore_t answered = dispatch_semaphore_create(0);
        [context evaluatePolicy:LAPolicyDeviceOwnerAuthentication
                localizedReason:@(question)
                          reply:^(BOOL agreed, NSError *refusal) {
                            if (agreed) {
                                answer = AGREED;
                            } else if (refusal.code == LAErrorUserCancel ||
                                       refusal.code == LAErrorAuthenticationFailed) {
                                answer = REFUSED;
                            }
                            dispatch_semaphore_signal(answered);
                          }];
        dispatch_time_t limit = dispatch_time(DISPATCH_TIME_NOW, (int64_t)seconds * NSEC_PER_SEC);
        if (dispatch_semaphore_wait(answered, limit) != 0) {
            [context invalidate];
            return TIMED_OUT;
        }
        return answer;
    }
}
