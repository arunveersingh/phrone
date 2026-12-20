// R1s presence probe (decision 065 §2). Throwaway spike code, not shipped.
// Build: clang -fobjc-arc -O -framework Foundation -framework LocalAuthentication \
//          -framework Security specs/R1s/probe/presence-probe.m -o .worktrees/r1s/presence-probe
// Usage: presence-probe <mode>
//   la-can          LocalAuthentication: which policies can be evaluated (no prompt)
//   la-eval         LocalAuthentication: evaluate deviceOwnerAuthentication (prompts)
//   kc-add-dp       Keychain: add an item with user presence, data-protection keychain
//   kc-add-legacy   Keychain: same, file-based (legacy) keychain
//   kc-read-dp      Keychain: read the dp item (prompts if the item exists)
//   kc-read-legacy  Keychain: read the legacy item (prompts if the item exists)
//   kc-delete       Keychain: delete both probe items
// Every mode prints one line per check: <mode> <OK|FAIL> <detail> elapsed_ms=<n>
#import <Foundation/Foundation.h>
#import <LocalAuthentication/LocalAuthentication.h>
#import <Security/Security.h>

static NSString *const kService = @"phrone.r1s.probe";
static NSString *const kReason = @"Phrone spike R1s: test the owner presence check";

static void out(NSString *mode, BOOL ok, NSString *detail, NSDate *start) {
    long ms = (long)([[NSDate date] timeIntervalSinceDate:start] * 1000);
    printf("%s %s %s elapsed_ms=%ld\n", mode.UTF8String, ok ? "OK" : "FAIL", detail.UTF8String, ms);
    fflush(stdout);
}

static NSString *secMsg(OSStatus st) {
    CFStringRef m = SecCopyErrorMessageString(st, NULL);
    NSString *s = [NSString stringWithFormat:@"status=%d (%@)", (int)st, m ? (__bridge NSString *)m : @"?"];
    if (m) CFRelease(m);
    return s;
}

static NSMutableDictionary *baseQuery(BOOL dp) {
    NSMutableDictionary *q = [@{
        (__bridge id)kSecClass: (__bridge id)kSecClassGenericPassword,
        (__bridge id)kSecAttrService: [kService stringByAppendingString:dp ? @".dp" : @".legacy"],
        (__bridge id)kSecAttrAccount: @"presence",
    } mutableCopy];
    if (dp) q[(__bridge id)kSecUseDataProtectionKeychain] = @YES;
    return q;
}

static void addItem(BOOL dp, NSString *mode) {
    NSDate *start = [NSDate date];
    CFErrorRef err = NULL;
    SecAccessControlRef ac = SecAccessControlCreateWithFlags(NULL, kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
                                                             kSecAccessControlUserPresence, &err);
    if (!ac) { out(mode, NO, [NSString stringWithFormat:@"access-control error %@", err], start); return; }
    NSMutableDictionary *q = baseQuery(dp);
    q[(__bridge id)kSecAttrAccessControl] = (__bridge id)ac;
    q[(__bridge id)kSecValueData] = [@"probe" dataUsingEncoding:NSUTF8StringEncoding];
    OSStatus st = SecItemAdd((__bridge CFDictionaryRef)q, NULL);
    CFRelease(ac);
    out(mode, st == errSecSuccess, secMsg(st), start);
}

static void readItem(BOOL dp, NSString *mode) {
    NSDate *start = [NSDate date];
    LAContext *ctx = [LAContext new];
    ctx.localizedReason = kReason;
    NSMutableDictionary *q = baseQuery(dp);
    q[(__bridge id)kSecReturnData] = @YES;
    q[(__bridge id)kSecUseAuthenticationContext] = ctx;
    CFTypeRef res = NULL;
    OSStatus st = SecItemCopyMatching((__bridge CFDictionaryRef)q, &res);
    if (res) CFRelease(res);
    out(mode, st == errSecSuccess, secMsg(st), start);
}

int main(int argc, const char **argv) {
    @autoreleasepool {
        NSString *mode = argc > 1 ? @(argv[1]) : @"";
        if ([mode isEqualToString:@"la-can"]) {
            NSArray *names = @[@"owner", @"biometrics"];
            LAPolicy pols[2] = {LAPolicyDeviceOwnerAuthentication, LAPolicyDeviceOwnerAuthenticationWithBiometrics};
            for (int i = 0; i < 2; i++) {
                NSDate *start = [NSDate date];
                LAContext *ctx = [LAContext new];
                NSError *e = nil;
                BOOL ok = [ctx canEvaluatePolicy:pols[i] error:&e];
                out(mode, ok, [NSString stringWithFormat:@"policy=%@ biometry=%ld error=%@", names[i],
                               (long)ctx.biometryType, e ? [NSString stringWithFormat:@"%ld %@", (long)e.code, e.localizedDescription] : @"none"], start);
            }
        } else if ([mode isEqualToString:@"la-eval"]) {
            NSDate *start = [NSDate date];
            LAContext *ctx = [LAContext new];
            dispatch_semaphore_t sem = dispatch_semaphore_create(0);
            __block BOOL passed = NO;
            __block NSString *detail = @"";
            [ctx evaluatePolicy:LAPolicyDeviceOwnerAuthentication localizedReason:kReason reply:^(BOOL ok, NSError *e) {
                passed = ok;
                detail = ok ? @"passed" : [NSString stringWithFormat:@"error=%ld %@", (long)e.code, e.localizedDescription];
                dispatch_semaphore_signal(sem);
            }];
            // A prompt nobody answers must not hang the probe: 120 s cap.
            if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 120 * NSEC_PER_SEC)) != 0) {
                [ctx invalidate];
                out(mode, NO, @"timeout-120s (no answer; context invalidated)", start);
            } else {
                out(mode, passed, detail, start);
            }
        } else if ([mode isEqualToString:@"kc-add-dp"]) addItem(YES, mode);
        else if ([mode isEqualToString:@"kc-add-legacy"]) addItem(NO, mode);
        else if ([mode isEqualToString:@"kc-read-dp"]) readItem(YES, mode);
        else if ([mode isEqualToString:@"kc-read-legacy"]) readItem(NO, mode);
        else if ([mode isEqualToString:@"kc-delete"]) {
            for (int dp = 1; dp >= 0; dp--) {
                NSDate *start = [NSDate date];
                OSStatus st = SecItemDelete((__bridge CFDictionaryRef)baseQuery(dp));
                out(mode, st == errSecSuccess || st == errSecItemNotFound,
                    [NSString stringWithFormat:@"%@ %@", dp ? @"dp" : @"legacy", secMsg(st)], start);
            }
        } else {
            fprintf(stderr, "usage: presence-probe la-can|la-eval|kc-add-dp|kc-add-legacy|kc-read-dp|kc-read-legacy|kc-delete\n");
            return 2;
        }
    }
    return 0;
}
