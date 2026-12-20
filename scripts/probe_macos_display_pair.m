// Add a virtual 2× display beside the 1× display of a disposable macOS VM
// and make it the main display, so a window can move between two scales.
//
// Test-only. It uses CoreGraphics' private CGVirtualDisplay classes, as
// probe_macos_retina_display.m does on GitHub-hosted runners, and refuses
// to run anywhere but a virtual Mac. The display exists while this process
// runs; stop the process to remove it.
//
//     probe_macos_display_pair REPORT [WIDTH HEIGHT]
//
// WIDTH × HEIGHT is the 2× display's size in points (default 1512 × 982,
// the default size of a 14-inch MacBook Pro). The new display becomes the
// main display at the origin, and every other display is placed to its
// right, top edges aligned. REPORT receives both displays' ids, bounds,
// modes and AppKit backing scales once WindowServer has applied the layout.
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#include <signal.h>
#include <sys/sysctl.h>

@protocol PairVirtualDisplay
- (instancetype)initWithDescriptor:(id)descriptor;
- (BOOL)applySettings:(id)settings;
- (unsigned int)displayID;
@end

@protocol PairDisplayMode
- (instancetype)initWithWidth:(unsigned int)width
                       height:(unsigned int)height
                  refreshRate:(double)refreshRate;
@end

static int fail(NSString *reason) {
    fprintf(stderr, "display pair: %s\n", reason.UTF8String);
    return 1;
}

static NSString *sysctlString(const char *name) {
    size_t size = 0;
    if (sysctlbyname(name, NULL, &size, NULL, 0) != 0 || size == 0) return @"";
    NSMutableData *data = [NSMutableData dataWithLength:size];
    if (sysctlbyname(name, data.mutableBytes, &size, NULL, 0) != 0) return @"";
    return [NSString stringWithUTF8String:data.bytes] ?: @"";
}

static int sysctlInt(const char *name) {
    int value = 0;
    size_t size = sizeof(value);
    if (sysctlbyname(name, &value, &size, NULL, 0) != 0) return 0;
    return value;
}

static NSArray<NSDictionary *> *displayReport(void) {
    NSMutableDictionary<NSNumber *, NSScreen *> *screens = [NSMutableDictionary dictionary];
    for (NSScreen *screen in NSScreen.screens) {
        NSNumber *number = screen.deviceDescription[@"NSScreenNumber"];
        if (number) screens[number] = screen;
    }
    NSMutableArray *displays = [NSMutableArray array];
    CGDirectDisplayID ids[16];
    uint32_t count = 0;
    if (CGGetOnlineDisplayList(16, ids, &count) != kCGErrorSuccess) return displays;
    for (uint32_t i = 0; i < count; ++i) {
        CGDirectDisplayID id = ids[i];
        CGDisplayModeRef mode = CGDisplayCopyDisplayMode(id);
        CGRect bounds = CGDisplayBounds(id);
        NSScreen *screen = screens[@(id)];
        [displays addObject:@{
            @"display_id": @(id),
            @"main": @(CGDisplayIsMain(id) != 0),
            @"active": @(CGDisplayIsActive(id) != 0),
            @"mirrored": @(CGDisplayIsInMirrorSet(id) != 0),
            @"bounds": @[@(bounds.origin.x), @(bounds.origin.y), @(bounds.size.width), @(bounds.size.height)],
            @"mode_points": mode ? @[@(CGDisplayModeGetWidth(mode)), @(CGDisplayModeGetHeight(mode))] : @[],
            @"mode_pixels": mode ? @[@(CGDisplayModeGetPixelWidth(mode)), @(CGDisplayModeGetPixelHeight(mode))] : @[],
            @"appkit_name": screen ? screen.localizedName : NSNull.null,
            @"appkit_backing_scale": screen ? @(screen.backingScaleFactor) : NSNull.null,
        }];
        if (mode) CGDisplayModeRelease(mode);
    }
    return displays;
}

static void stop(int signal) { exit(0); }

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        if (argc != 2 && argc != 4) return fail(@"usage: probe_macos_display_pair REPORT [WIDTH HEIGHT]");
        // Only a virtual Mac: Apple's Virtualization framework guests report
        // VirtualMac and a hypervisor. A physical Mac keeps its displays.
        NSString *model = sysctlString("hw.model");
        if (![model hasPrefix:@"VirtualMac"] || sysctlInt("kern.hv_vmm_present") != 1) {
            return fail(@"runs only in a disposable macOS virtual machine");
        }
        unsigned int width = argc == 4 ? (unsigned int)atoi(argv[2]) : 1512;
        unsigned int height = argc == 4 ? (unsigned int)atoi(argv[3]) : 982;
        if (width < 800 || height < 600 || width > 3000 || height > 2000) return fail(@"unexpected display size");
        Class descriptorType = NSClassFromString(@"CGVirtualDisplayDescriptor");
        Class displayType = NSClassFromString(@"CGVirtualDisplay");
        Class settingsType = NSClassFromString(@"CGVirtualDisplaySettings");
        Class modeType = NSClassFromString(@"CGVirtualDisplayMode");
        if (!descriptorType || !displayType || !settingsType || !modeType) {
            return fail(@"WindowServer virtual display classes are unavailable");
        }
        signal(SIGTERM, stop);
        signal(SIGINT, stop);

        [NSApplication.sharedApplication setActivationPolicy:NSApplicationActivationPolicyAccessory];
        id descriptor = [descriptorType new];
        id settings = [settingsType new];
        __attribute__((objc_precise_lifetime)) id<PairVirtualDisplay> display = nil;
        @try {
            [descriptor setValue:@"Virtual Retina" forKey:@"name"];
            [descriptor setValue:@(width * 2) forKey:@"maxPixelsWide"];
            [descriptor setValue:@(height * 2) forKey:@"maxPixelsHigh"];
            [descriptor setValue:@16340 forKey:@"vendorID"];
            [descriptor setValue:@2 forKey:@"productID"];
            [descriptor setValue:@(NSProcessInfo.processInfo.processIdentifier) forKey:@"serialNum"];
            [descriptor setValue:dispatch_get_main_queue() forKey:@"queue"];
            // A 14-inch panel: 302 × 196 mm, about 254 pixels per inch at 2×.
            [descriptor setValue:[NSValue valueWithSize:NSMakeSize(302, 196)] forKey:@"sizeInMillimeters"];
            [descriptor setValue:[NSValue valueWithPoint:NSMakePoint(.640, .330)] forKey:@"redPrimary"];
            [descriptor setValue:[NSValue valueWithPoint:NSMakePoint(.300, .600)] forKey:@"greenPrimary"];
            [descriptor setValue:[NSValue valueWithPoint:NSMakePoint(.150, .060)] forKey:@"bluePrimary"];
            [descriptor setValue:[NSValue valueWithPoint:NSMakePoint(.3127, .3290)] forKey:@"whitePoint"];
            display = [(id<PairVirtualDisplay>)[displayType alloc] initWithDescriptor:descriptor];
            if (!display) return fail(@"WindowServer rejected the display descriptor");
            id mode = [(id<PairDisplayMode>)[modeType alloc] initWithWidth:width height:height refreshRate:60.0];
            [settings setValue:@1 forKey:@"hiDPI"];
            [settings setValue:@[mode] forKey:@"modes"];
            [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.2]];
            if (![display applySettings:settings]) return fail(@"WindowServer rejected the HiDPI mode");
        } @catch (NSException *exception) {
            return fail(exception.reason);
        }
        CGDirectDisplayID virtualID = [display displayID];

        // Wait for the display to come online at its 2× size.
        NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:10];
        while (deadline.timeIntervalSinceNow > 0) {
            CGRect bounds = CGDisplayBounds(virtualID);
            if (CGDisplayIsActive(virtualID) && bounds.size.width == width && bounds.size.height == height) break;
            [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.1]];
        }

        // The virtual display at the origin becomes the main display (the
        // one with the menu bar); the others go to its right.
        CGDisplayConfigRef config = NULL;
        if (CGBeginDisplayConfiguration(&config) != kCGErrorSuccess) return fail(@"cannot begin a display configuration");
        CGConfigureDisplayOrigin(config, virtualID, 0, 0);
        CGDirectDisplayID ids[16];
        uint32_t count = 0;
        CGGetOnlineDisplayList(16, ids, &count);
        int32_t x = (int32_t)width;
        for (uint32_t i = 0; i < count; ++i) {
            if (ids[i] == virtualID) continue;
            CGConfigureDisplayOrigin(config, ids[i], x, 0);
            x += (int32_t)CGDisplayBounds(ids[i]).size.width;
        }
        CGError applied = CGCompleteDisplayConfiguration(config, kCGConfigureForSession);
        if (applied != kCGErrorSuccess) return fail([NSString stringWithFormat:@"display layout rejected (%d)", applied]);

        deadline = [NSDate dateWithTimeIntervalSinceNow:10];
        while (deadline.timeIntervalSinceNow > 0) {
            CGRect bounds = CGDisplayBounds(virtualID);
            BOOL others = YES;
            CGGetOnlineDisplayList(16, ids, &count);
            for (uint32_t i = 0; i < count; ++i) {
                if (ids[i] != virtualID && CGDisplayBounds(ids[i]).origin.x < width) others = NO;
            }
            if (CGDisplayIsMain(virtualID) && CGRectEqualToRect(bounds, CGRectMake(0, 0, width, height)) && others &&
                count >= 2) {
                NSDictionary *report = @{
                    @"virtual_display_id": @(virtualID),
                    @"requested_points": @[@(width), @(height)],
                    @"requested_pixels": @[@(width * 2), @(height * 2)],
                    @"displays": displayReport(),
                    @"model": model,
                    @"platform": NSProcessInfo.processInfo.operatingSystemVersionString,
                };
                NSData *json = [NSJSONSerialization dataWithJSONObject:report
                                                               options:NSJSONWritingPrettyPrinted | NSJSONWritingSortedKeys
                                                                 error:nil];
                if (![json writeToFile:@(argv[1]) atomically:YES]) return fail(@"could not write the report");
                while (true) [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:1]];
            }
            [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.1]];
        }
        NSData *json = [NSJSONSerialization dataWithJSONObject:@{@"virtual_display_id": @(virtualID), @"displays": displayReport()}
                                                       options:NSJSONWritingPrettyPrinted error:nil];
        fprintf(stderr, "%s\n", [[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding].UTF8String);
        return fail(@"WindowServer did not apply the two-display layout");
    }
}
