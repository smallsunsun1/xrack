#import <UIKit/UIKit.h>
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wnullability-completeness"
#include <xrack/host.h>
#pragma clang diagnostic pop

static uint64_t next_print = 1;
static uint64_t active_print;
static xrack_ios_pdf_print_reply active_reply;

static void finish_print(uint64_t token, BOOL accepted, NSString *error) {
    if (active_print != token) return;
    xrack_ios_pdf_print_reply reply = active_reply;
    active_reply = nil;
    active_print = 0;
    UIPrintInteractionController.sharedPrintController.printingItem = nil;
    if (reply) reply(accepted, error);
}

uint64_t xrack_ios_print_pdf(UIView *anchor, NSURL *file, NSString *title,
                            xrack_ios_pdf_print_reply reply) {
    if (active_print || !anchor.window) {
        reply(0, @"Printing requires a visible view with no open print panel.");
        return 0;
    }
    if (![UIPrintInteractionController isPrintingAvailable]) {
        reply(0, @"Printing is unavailable on this device.");
        return 0;
    }
    if (!file.isFileURL || !title.length) {
        reply(0, @"Printing requires a local PDF and a job name.");
        return 0;
    }
    // Only accept a readable PDF, even if UIKit can print other formats.
    CGPDFDocumentRef document = CGPDFDocumentCreateWithURL((__bridge CFURLRef)file);
    BOOL valid = document && CGPDFDocumentIsUnlocked(document) &&
        CGPDFDocumentAllowsPrinting(document) && CGPDFDocumentGetNumberOfPages(document) > 0;
    if (document) CGPDFDocumentRelease(document);
    if (!valid || ![UIPrintInteractionController canPrintURL:file]) {
        reply(0, @"The file is not a readable, printable PDF.");
        return 0;
    }

    UIPrintInteractionController *controller = UIPrintInteractionController.sharedPrintController;
    UIPrintInfo *info = [UIPrintInfo printInfo];
    info.jobName = title;
    info.outputType = UIPrintInfoOutputGeneral;
    controller.printInfo = info;
    controller.printingItem = file;
    uint64_t token = next_print++;
    active_print = token;
    active_reply = [reply copy];
    UIPrintInteractionCompletionHandler completion =
        ^(UIPrintInteractionController *printing, BOOL completed, NSError *error) {
            finish_print(token, completed, error.localizedDescription);
        };
    BOOL opened;
    if (anchor.traitCollection.userInterfaceIdiom == UIUserInterfaceIdiomPad) {
        CGRect bounds = anchor.bounds;
        CGRect source = CGRectMake(CGRectGetMidX(bounds), CGRectGetMidY(bounds), 1, 1);
        opened = [controller presentFromRect:source inView:anchor animated:YES completionHandler:completion];
    } else {
        opened = [controller presentAnimated:YES completionHandler:completion];
    }
    if (!opened) finish_print(token, NO, @"iOS could not present the print panel.");
    return active_print == token ? token : 0;
}

void xrack_ios_cancel_pdf_print(uint64_t token) {
    if (!token || active_print != token) return;
    [UIPrintInteractionController.sharedPrintController dismissAnimated:NO];
    finish_print(token, NO, nil);
}
