#import <UIKit/UIKit.h>
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wnullability-completeness"
#include <xrack/host.h>
#pragma clang diagnostic pop

@interface XRackBackgroundDownloads : NSObject<NSURLSessionDownloadDelegate>
@property(nonatomic, copy) NSString *identifier;
@property(nonatomic, strong) NSURLSession *backgroundSession;
@property(nonatomic, strong) NSMutableArray<void (^)(void)> *completionHandlers;
@end

static NSError *invalid_id(void) {
    return [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileReadInvalidFileNameError userInfo:nil];
}

static NSString *canonical_id(NSString *value) {
    return value ? [[NSUUID alloc] initWithUUIDString:value].UUIDString : nil;
}

static NSData *read_record(NSURL *url, NSError **error) {
    NSError *failure = nil;
    NSData *data = [NSData dataWithContentsOfURL:url options:0 error:&failure];
    if (!data && !([failure.domain isEqualToString:NSCocoaErrorDomain] &&
                   failure.code == NSFileReadNoSuchFileError)) {
        *error = failure;
    }
    return data;
}

static NSDictionary *read_state(NSURL *url, NSError **error) {
    NSData *data = read_record(url, error);
    if (!data) return nil;
    id json = [NSJSONSerialization JSONObjectWithData:data options:0 error:error];
    if (!json) return nil;
    if ([json isKindOfClass:NSDictionary.class] && [json[@"state"] isKindOfClass:NSString.class]) {
        return json;
    }
    *error = [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileReadCorruptFileError userInfo:nil];
    return nil;
}

static BOOL write_state(NSURL *url, NSDictionary *state, NSError **error) {
    NSData *data = [NSJSONSerialization dataWithJSONObject:state options:0 error:error];
    return data && [data writeToURL:url options:NSDataWritingAtomic error:error];
}

@implementation XRackBackgroundDownloads

+ (instancetype)shared {
    static XRackBackgroundDownloads *downloads;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        downloads = [self new];
        NSString *bundle = NSBundle.mainBundle.bundleIdentifier ?: @"dev.xrack";
        downloads.identifier = [bundle stringByAppendingString:@".xrack-downloads"];
        downloads.completionHandlers = [NSMutableArray new];
    });
    return downloads;
}

- (NSURLSession *)session {
    if (self.backgroundSession) return self.backgroundSession;
    NSURLSessionConfiguration *config =
        [NSURLSessionConfiguration backgroundSessionConfigurationWithIdentifier:self.identifier];
    config.sessionSendsLaunchEvents = YES;
    self.backgroundSession = [NSURLSession sessionWithConfiguration:config delegate:self
                                                       delegateQueue:NSOperationQueue.mainQueue];
    return self.backgroundSession;
}

- (NSURL *)fileForID:(NSString *)id error:(NSError **)error {
    NSFileManager *files = NSFileManager.defaultManager;
    NSURL *support = [files URLForDirectory:NSApplicationSupportDirectory inDomain:NSUserDomainMask
                         appropriateForURL:nil create:YES error:error];
    if (!support) return nil;
    NSURL *directory = [support URLByAppendingPathComponent:@"XRackDownloads" isDirectory:YES];
    return [files createDirectoryAtURL:directory withIntermediateDirectories:YES attributes:nil error:error]
        ? [directory URLByAppendingPathComponent:id isDirectory:NO] : nil;
}

- (void)taskForID:(NSString *)id reply:(void (^)(NSURLSessionTask *))reply {
    [[self session] getAllTasksWithCompletionHandler:^(NSArray<NSURLSessionTask *> *tasks) {
        NSURLSessionTask *match = nil;
        for (NSURLSessionTask *task in tasks) {
            if ([task.taskDescription isEqualToString:id]) {
                match = task;
                break;
            }
        }
        // Serialize records and callbacks with the download delegate queue.
        dispatch_async(dispatch_get_main_queue(), ^{ reply(match); });
    }];
}

- (void)URLSession:(NSURLSession *)session downloadTask:(NSURLSessionDownloadTask *)task
    didFinishDownloadingToURL:(NSURL *)temporary {
    NSString *id = canonical_id(task.taskDescription);
    if (!id) return;
    NSError *error = nil;
    NSURL *file = [self fileForID:id error:&error];
    if (!file) return;
    NSURL *record = [file URLByAppendingPathExtension:@"json"];
    if (![read_state(record, &error)[@"state"] isEqualToString:@"queued"]) return;

    NSInteger status = [task.response isKindOfClass:NSHTTPURLResponse.class]
        ? [(NSHTTPURLResponse *)task.response statusCode] : 0;
    if (status < 200 || status >= 300) {
        write_state(record, @{@"state": @"failed", @"errorCode": @(status)}, &error);
        return;
    }
    if ([NSFileManager.defaultManager moveItemAtURL:temporary toURL:file error:&error]) {
        write_state(record, @{@"state": @"completed"}, &error);
    } else {
        write_state(record, @{@"state": @"failed", @"errorCode": @(error.code)}, &error);
    }
}

- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task
    didCompleteWithError:(NSError *)failure {
    NSString *id = canonical_id(task.taskDescription);
    if (!failure || !id) return;
    NSError *error = nil;
    NSURL *record = [[self fileForID:id error:&error] URLByAppendingPathExtension:@"json"];
    if (record && [read_state(record, &error)[@"state"] isEqualToString:@"queued"]) {
        write_state(record, @{@"state": @"failed", @"errorCode": @(failure.code)}, &error);
    }
}

- (void)URLSessionDidFinishEventsForBackgroundURLSession:(NSURLSession *)session {
    NSArray<void (^)(void)> *handlers = [self.completionHandlers copy];
    [self.completionHandlers removeAllObjects];
    for (void (^handler)(void) in handlers) handler();
}
@end

NSString *xrack_ios_download_enqueue(NSURL *url, NSError **error) {
    NSString *scheme = url.scheme.lowercaseString;
    if (!url.host.length || !([scheme isEqualToString:@"https"] || [scheme isEqualToString:@"http"])) {
        *error = [NSError errorWithDomain:NSURLErrorDomain code:NSURLErrorUnsupportedURL userInfo:nil];
        return nil;
    }
    XRackBackgroundDownloads *downloads = [XRackBackgroundDownloads shared];
    NSString *id = NSUUID.UUID.UUIDString;
    NSURL *file = [downloads fileForID:id error:error];
    if (!file || !write_state([file URLByAppendingPathExtension:@"json"], @{@"state": @"queued"}, error)) {
        return nil;
    }
    NSURLSessionDownloadTask *task = [[downloads session] downloadTaskWithURL:url];
    task.taskDescription = id;
    [task resume];
    return id;
}

static void reply_status(NSURL *file, NSURLSessionTask *task, xrack_ios_download_status_reply reply) {
    NSError *error = nil;
    NSDictionary *record = read_state([file URLByAppendingPathExtension:@"json"], &error);
    if (!record) {
        reply(0, 0, -1, 0, nil, error);
        return;
    }
    NSDictionary *attributes = [NSFileManager.defaultManager attributesOfItemAtPath:file.path error:&error];
    if (attributes) {
        int64_t size = (int64_t)attributes.fileSize;
        reply(3, size, size, 0, file.path, nil);
    } else if ([record[@"state"] isEqualToString:@"completed"]) {
        reply(4, 0, -1, error.code, nil, nil);
    } else if ([record[@"state"] isEqualToString:@"failed"]) {
        reply(4, 0, -1, [record[@"errorCode"] longLongValue], nil, nil);
    } else if (task) {
        int32_t state = task.countOfBytesReceived > 0 ? 2 : 1;
        reply(state, task.countOfBytesReceived, task.countOfBytesExpectedToReceive, 0, nil, nil);
    } else {
        reply(1, 0, -1, 0, nil, nil);
    }
}

void xrack_ios_download_status(NSString *value, xrack_ios_download_status_reply reply) {
    NSString *id = canonical_id(value);
    if (!id) { reply(0, 0, -1, 0, nil, invalid_id()); return; }
    XRackBackgroundDownloads *downloads = [XRackBackgroundDownloads shared];
    NSError *error = nil;
    NSURL *file = [downloads fileForID:id error:&error];
    NSDictionary *record = file ? read_state([file URLByAppendingPathExtension:@"json"], &error) : nil;
    if (!record) { reply(0, 0, -1, 0, nil, error); return; }
    if ([record[@"state"] isEqualToString:@"queued"]) {
        [downloads taskForID:id reply:^(NSURLSessionTask *task) { reply_status(file, task, reply); }];
    } else {
        reply_status(file, nil, reply);
    }
}

void xrack_ios_download_remove(NSString *value, xrack_ios_download_remove_reply reply) {
    NSString *id = canonical_id(value);
    if (!id) { reply(0, invalid_id()); return; }
    XRackBackgroundDownloads *downloads = [XRackBackgroundDownloads shared];
    NSError *error = nil;
    NSURL *file = [downloads fileForID:id error:&error];
    NSURL *record = [file URLByAppendingPathExtension:@"json"];
    NSDictionary *state = record ? read_state(record, &error) : nil;
    if (!state) { reply(0, error); return; }
    NSFileManager *files = NSFileManager.defaultManager;
    if ([files fileExistsAtPath:file.path] && ![files removeItemAtURL:file error:&error]) {
        reply(0, error);
        return;
    }
    if (![files removeItemAtURL:record error:&error]) { reply(0, error); return; }
    if ([state[@"state"] isEqualToString:@"queued"]) {
        [downloads taskForID:id reply:^(NSURLSessionTask *task) {
            [task cancel];
            reply(1, nil);
        }];
    } else {
        reply(1, nil);
    }
}

int32_t xrack_ios_download_background_events(NSString *identifier, void (^completion)(void)) {
    XRackBackgroundDownloads *downloads = [XRackBackgroundDownloads shared];
    if (![identifier isEqualToString:downloads.identifier]) return 0;
    [downloads.completionHandlers addObject:[completion copy]];
    [downloads session];
    return 1;
}

// Winit selects the principal class from Info.plist and leaves the app delegate
// to the host. Keep the download delegate alive across all window scenes.
@interface XRackDownloadAppDelegate : NSObject<UIApplicationDelegate>
@end
@implementation XRackDownloadAppDelegate
- (void)application:(UIApplication *)app handleEventsForBackgroundURLSession:(NSString *)identifier
  completionHandler:(void (^)(void))completion {
    if (!xrack_ios_download_background_events(identifier, completion)) completion();
}
@end

@interface XRackApplication : UIApplication
@property(nonatomic, strong) XRackDownloadAppDelegate *downloadDelegate;
@end
@implementation XRackApplication
- (instancetype)init {
    self = [super init];
    if (self) {
        self.downloadDelegate = [XRackDownloadAppDelegate new];
        self.delegate = self.downloadDelegate;
    }
    return self;
}
@end

void xrack_ios_prepare_download_application(void) {
    // Keep the principal class linked even when an app only receives events
    // for downloads from a previous version.
    [XRackApplication class];
}
