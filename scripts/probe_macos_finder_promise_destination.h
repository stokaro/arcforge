#import <AppKit/AppKit.h>

@interface FinderProbeSourceView : NSView
@end

NS_ASSUME_NONNULL_BEGIN

/// Holds one choice for every promise on the same serial queue.
@interface FinderProbeBatch : NSObject
@end

@interface FinderProbePromise : NSObject <NSFilePromiseProviderDelegate>
- (instancetype)initWithName:(NSString *)name contents:(NSData *)contents
                       directory:(NSURL *)directory askAboutConflict:(BOOL)askAboutConflict
                         queue:(NSOperationQueue *)queue batch:(nullable FinderProbeBatch *)batch;
@end

NS_ASSUME_NONNULL_END
