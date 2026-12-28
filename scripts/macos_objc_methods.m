// Print the name of every method that the Objective-C classes of this macOS have,
// once each. For scripts/check_mas_public_api.py, which looks for those that no
// header has. It only reads.
#import <AppKit/AppKit.h>
#import <Quartz/Quartz.h>
#import <objc/runtime.h>

int main(void) {
    @autoreleasepool {
        NSMutableSet<NSString *> *names = [NSMutableSet set];
        unsigned count;
        Class *classes = objc_copyClassList(&count);
        for (unsigned index = 0; index < count; index++) {
            for (int meta = 0; meta < 2; meta++) {
                Class one = meta ? object_getClass(classes[index]) : classes[index];
                unsigned found;
                Method *methods = class_copyMethodList(one, &found);
                for (unsigned at = 0; at < found; at++) {
                    [names addObject:@(sel_getName(method_getName(methods[at])))];
                }
                free(methods);
            }
        }
        free(classes);
        for (NSString *name in names) puts(name.UTF8String);
        // Linked, so that its classes are here.
        return [PDFDocument class] == Nil;
    }
}
