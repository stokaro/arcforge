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
        NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:8];
        while (deadline.timeIntervalSinceNow > 0) {
            for (NSScreen *screen in NSScreen.screens) {
                NSNumber *screenID = screen.deviceDescription[@"NSScreenNumber"];
                if (screenID.unsignedIntValue != displayID || screen.backingScaleFactor != 2) {
                    continue;
                }
                CGDisplayModeRef mode = CGDisplayCopyDisplayMode(displayID);
                if (!mode) {
                    continue;
                }
                size_t pointWidth = CGDisplayModeGetWidth(mode), pointHeight = CGDisplayModeGetHeight(mode);
                size_t pixelWidth = CGDisplayModeGetPixelWidth(mode), pixelHeight = CGDisplayModeGetPixelHeight(mode);
                CGDisplayModeRelease(mode);
                if (pointWidth * 2 != pixelWidth || pointHeight * 2 != pixelHeight) {
                    continue;
                }
                CGRect bounds = CGDisplayBounds(displayID);
                NSDictionary *report = @{
                    @"display_id": @(displayID),
                    @"backing_scale": @(screen.backingScaleFactor),
                    @"mode_points": @[@(pointWidth), @(pointHeight)],
                    @"mode_pixels": @[@(pixelWidth), @(pixelHeight)],
                    @"bounds": @[@(bounds.origin.x), @(bounds.origin.y), @(bounds.size.width), @(bounds.size.height)],
                    @"platform": process.operatingSystemVersionString,
                };
                NSData *json = [NSJSONSerialization dataWithJSONObject:report options:NSJSONWritingPrettyPrinted error:nil];
                if (![json writeToFile:@(argv[1]) atomically:YES]) {
                    return fail(@"could not write detected display mode");
                }
                // The hosted job stops this owner after the captures.
                while (true) {
                    [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:1]];
                }
            }
            [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.1]];
        }
        return fail(@"NSScreen did not expose a matching 2× display");
    }
}
