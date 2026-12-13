#import <QuickLook/QuickLook.h>
#import <objc/runtime.h>
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wnullability-completeness"
#include <xrack/host.h>
#pragma clang diagnostic pop

@interface XRackPreviewDocument : NSObject <QLPreviewItem, QLPreviewControllerDataSource, QLPreviewControllerDelegate>
@property(nonatomic, strong) NSURL *previewItemURL;
@property(nonatomic, copy) xrack_ios_document_preview_reply dismissed;
@end

@implementation XRackPreviewDocument

- (NSInteger)numberOfPreviewItemsInPreviewController:(QLPreviewController *)controller {
    return 1;
}

- (id<QLPreviewItem>)previewController:(QLPreviewController *)controller previewItemAtIndex:(NSInteger)index {
    return self;
}

- (QLPreviewItemEditingMode)previewController:(QLPreviewController *)controller
                   editingModeForPreviewItem:(id<QLPreviewItem>)item {
    return QLPreviewItemEditingModeDisabled;
}

- (void)previewControllerDidDismiss:(QLPreviewController *)controller {
    xrack_ios_document_preview_reply dismissed = self.dismissed;
    self.dismissed = nil;
    if (dismissed) dismissed();
}

@end

UIViewController *xrack_ios_document_preview_create(NSURL *file, xrack_ios_document_preview_reply reply) {
    XRackPreviewDocument *document = [XRackPreviewDocument new];
    document.previewItemURL = file;
    if (![QLPreviewController canPreviewItem:document]) return nil;
    document.dismissed = reply;
    QLPreviewController *controller = [QLPreviewController new];
    controller.dataSource = document;
    controller.delegate = document;
    // Quick Look keeps weak references to its delegate and data source.
    static uint8_t document_key;
    objc_setAssociatedObject(controller, &document_key, document, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    return controller;
}
