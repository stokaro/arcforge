#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>

@protocol ProbeVirtualDisplay
- (instancetype)initWithDescriptor:(id)descriptor;
- (BOOL)applySettings:(id)settings;
- (unsigned int)displayID;
@end

@protocol ProbeDisplayMode
- (instancetype)initWithWidth:(unsigned int)width
                       height:(unsigned int)height
                  refreshRate:(double)refreshRate;
@end

static int fail(NSString *reason) {
    fprintf(stderr, "Retina display probe: %s\n", reason.UTF8String);
    return 1;
}

static NSArray<NSDictionary *> *screenReport(void) {
    NSMutableArray *screens = [NSMutableArray array];
    for (NSScreen *screen in NSScreen.screens) {
        [screens addObject:@{
            @"display_id": screen.deviceDescription[@"NSScreenNumber"] ?: @0,
            @"backing_scale": @(screen.backingScaleFactor),
            @"frame": NSStringFromRect(screen.frame),
        }];
    }
    return screens;
}

static NSArray<NSDictionary *> *coreGraphicsReport(void) {
    NSMutableArray *displays = [NSMutableArray array];
    CGDirectDisplayID ids[16];
    uint32_t count = 0;
    if (CGGetOnlineDisplayList(16, ids, &count) != kCGErrorSuccess) {
        return displays;
    }
    for (uint32_t i = 0; i < count; ++i) {
        CGDirectDisplayID id = ids[i];
        CGDisplayModeRef mode = CGDisplayCopyDisplayMode(id);
        CGRect bounds = CGDisplayBounds(id);
        [displays addObject:@{
            @"display_id": @(id),
            @"active": @(CGDisplayIsActive(id)),
            @"mirror_set": @(CGDisplayIsInMirrorSet(id)),
            @"bounds": NSStringFromRect(bounds),
            @"mode_points": mode ? @[@(CGDisplayModeGetWidth(mode)), @(CGDisplayModeGetHeight(mode))] : @[],
            @"mode_pixels": mode ? @[@(CGDisplayModeGetPixelWidth(mode)), @(CGDisplayModeGetPixelHeight(mode))] : @[],
        }];
        if (mode) CGDisplayModeRelease(mode);
    }
    return displays;
}

static CGError makePrimary(CGDirectDisplayID retina, int32_t width) {
    CGDirectDisplayID original = CGMainDisplayID();
    if (original == retina) return kCGErrorSuccess;
    CGDisplayConfigRef config = NULL;
    CGError status = CGBeginDisplayConfiguration(&config);
    if (status != kCGErrorSuccess) return status;
    status = CGConfigureDisplayOrigin(config, original, width, 0);
    if (status == kCGErrorSuccess) status = CGConfigureDisplayOrigin(config, retina, 0, 0);
    if (status != kCGErrorSuccess) {
        CGCancelDisplayConfiguration(config);
        return status;
    }
    return CGCompleteDisplayConfiguration(config, kCGConfigureForAppOnly);
}

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        NSProcessInfo *process = NSProcessInfo.processInfo;
        NSDictionary *env = process.environment;
        if (argc != 2 || ![env[@"RUNNER_ENVIRONMENT"] isEqual:@"github-hosted"] ||
            ![env[@"GITHUB_ACTIONS"] isEqual:@"true"]) {
            return fail(@"use an isolated hosted runner and a new report path");
        }
        Class descriptorType = NSClassFromString(@"CGVirtualDisplayDescriptor");
        Class displayType = NSClassFromString(@"CGVirtualDisplay");
        Class settingsType = NSClassFromString(@"CGVirtualDisplaySettings");
        Class modeType = NSClassFromString(@"CGVirtualDisplayMode");
        if (!descriptorType || !displayType || !settingsType || !modeType) {
            return fail(@"WindowServer virtual display classes are unavailable");
        }

        // Test a 1480 × 960 point work area with an sRGB 2× framebuffer.
        unsigned int width = 1480, height = 960;
        [NSApplication.sharedApplication setActivationPolicy:NSApplicationActivationPolicyAccessory];
        id descriptor = [descriptorType new];
        id settings = [settingsType new];
        __attribute__((objc_precise_lifetime)) id<ProbeVirtualDisplay> display = nil;
        @try {
            [descriptor setValue:@"ArcForge HiDPI replay" forKey:@"name"];
            [descriptor setValue:@(width * 2) forKey:@"maxPixelsWide"];
            [descriptor setValue:@(height * 2) forKey:@"maxPixelsHigh"];
            [descriptor setValue:@16340 forKey:@"vendorID"];
            [descriptor setValue:@1 forKey:@"productID"];
            [descriptor setValue:@(process.processIdentifier) forKey:@"serialNum"];
            [descriptor setValue:dispatch_get_main_queue() forKey:@"queue"];
            [descriptor setValue:[NSValue valueWithSize:NSMakeSize(342, 222)] forKey:@"sizeInMillimeters"];
            [descriptor setValue:[NSValue valueWithPoint:NSMakePoint(.640, .330)] forKey:@"redPrimary"];
            [descriptor setValue:[NSValue valueWithPoint:NSMakePoint(.300, .600)] forKey:@"greenPrimary"];
            [descriptor setValue:[NSValue valueWithPoint:NSMakePoint(.150, .060)] forKey:@"bluePrimary"];
            [descriptor setValue:[NSValue valueWithPoint:NSMakePoint(.3127, .3290)] forKey:@"whitePoint"];
            display = [(id<ProbeVirtualDisplay>)[displayType alloc] initWithDescriptor:descriptor];
            if (!display) {
                return fail(@"WindowServer rejected the display descriptor");
            }
            id mode = [(id<ProbeDisplayMode>)[modeType alloc] initWithWidth:width height:height refreshRate:60.0];
            [settings setValue:@1 forKey:@"hiDPI"];
            [settings setValue:@[mode] forKey:@"modes"];
            [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.2]];
            if (![display applySettings:settings]) {
                return fail(@"WindowServer rejected the HiDPI mode");
            }
        } @catch (NSException *exception) {
            return fail(exception.reason);
        }

        CGDirectDisplayID displayID = [display displayID];
        // Inspect all modes on our virtual display before assuming which one
        // WindowServer selected. Apply a matching 2× mode only to this display.
        NSDictionary *options = @{(__bridge NSString *)kCGDisplayShowDuplicateLowResolutionModes: @YES};
        CFArrayRef modes = CGDisplayCopyAllDisplayModes(displayID, (__bridge CFDictionaryRef)options);
        NSMutableArray *advertisedModes = [NSMutableArray array];
        NSNumber *modeSetResult = nil;
        if (modes) {
            for (CFIndex i = 0; i < CFArrayGetCount(modes); ++i) {
                CGDisplayModeRef mode = (CGDisplayModeRef)CFArrayGetValueAtIndex(modes, i);
                size_t pointsWide = CGDisplayModeGetWidth(mode), pointsHigh = CGDisplayModeGetHeight(mode);
                size_t pixelsWide = CGDisplayModeGetPixelWidth(mode), pixelsHigh = CGDisplayModeGetPixelHeight(mode);
                [advertisedModes addObject:@{
                    @"points": @[@(pointsWide), @(pointsHigh)], @"pixels": @[@(pixelsWide), @(pixelsHigh)],
                }];
                if (!modeSetResult && pointsWide == width && pointsHigh == height &&
                    pixelsWide == width * 2 && pixelsHigh == height * 2) {
                    modeSetResult = @(CGDisplaySetDisplayMode(displayID, mode, NULL));
                }
            }
            CFRelease(modes);
        }
        NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:8];
        NSNumber *arrangementStatus = nil;
        while (deadline.timeIntervalSinceNow > 0) {
            CGRect bounds = CGDisplayBounds(displayID);
            if (CGDisplayIsActive(displayID) && !CGDisplayIsInMirrorSet(displayID) &&
                bounds.size.width == width && bounds.size.height == height) {
                if (!arrangementStatus) arrangementStatus = @(makePrimary(displayID, (int32_t)width));
                if (arrangementStatus.intValue != kCGErrorSuccess) {
                    return fail([NSString stringWithFormat:@"primary display arrangement returned %@", arrangementStatus]);
                }
                if (CGMainDisplayID() != displayID || !CGPointEqualToPoint(bounds.origin, CGPointZero)) {
                    [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.1]];
                    continue;
                }
                NSDictionary *report = @{
                    @"display_id": @(displayID),
                    @"active": @YES,
                    @"primary": @YES,
                    @"arrangement_scope": @"app-only",
                    @"requested_points": @[@(width), @(height)],
                    @"requested_pixels": @[@(width * 2), @(height * 2)],
                    @"bounds": @[@(bounds.origin.x), @(bounds.origin.y), @(bounds.size.width), @(bounds.size.height)],
                    @"core_graphics": coreGraphicsReport(),
                    @"owner_appkit": screenReport(),
                    @"platform": process.operatingSystemVersionString,
                };
                NSData *json = [NSJSONSerialization dataWithJSONObject:report options:NSJSONWritingPrettyPrinted error:nil];
                if (![json writeToFile:@(argv[1]) atomically:YES]) {
                    return fail(@"could not write detected display state");
                }
                // The separate AppKit client verifies scale after it launches.
                while (true) {
                    [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:1]];
                }
            }
            [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.1]];
        }
        NSDictionary *diagnostic = @{
            @"requested_display_id": @(displayID),
            @"advertised_modes": advertisedModes,
            @"set_mode_result": modeSetResult ?: NSNull.null,
            @"arrangement_result": arrangementStatus ?: NSNull.null,
            @"primary_display_id": @(CGMainDisplayID()),
            @"appkit": screenReport(),
            @"core_graphics": coreGraphicsReport(),
        };
        NSString *directory = [@(argv[1]) stringByDeletingLastPathComponent];
        NSData *diagnosticJSON = [NSJSONSerialization dataWithJSONObject:diagnostic options:NSJSONWritingPrettyPrinted error:nil];
        [diagnosticJSON writeToFile:[directory stringByAppendingPathComponent:@"display-diagnostic.json"] atomically:YES];
        return fail(@"WindowServer did not activate an independent virtual display");
    }
}
