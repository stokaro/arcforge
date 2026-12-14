#import "probe_macos_finder_promise_destination.h"

@implementation FinderProbeSourceView

// Used only by the deprecated drag source in the standalone Finder probe.
- (NSDragOperation)draggingSourceOperationMaskForLocal:(BOOL)local {
    return local ? NSDragOperationNone : NSDragOperationCopy;
}
@end
