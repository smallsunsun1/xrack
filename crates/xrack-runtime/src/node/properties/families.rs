//! A row associates one stateless behavior with its physical fields.
//! Multiple controls can share a layout. Each enum descriptor must still
//! agree with the concrete node before the control gets any references.
use super::*;
use crate::PropertyId as Id;
use crate::{Node, NodeBuilder, NodeEdit, items};

macro_rules! families {
    ($(
        $descriptor:ident($mode:ident $fields:ident) {
            access: $get:ident, $node_get:ident, $writer:ident;
            kinds: $first:ident $(| $alias:ident)*;
            $(variants: $($variant:ident => $kind:ident),+;)?
            $(scope: $scope:ident;)?
        }
    )+) => {
        #[derive(Clone,Debug,PartialEq)]
        pub(super) enum ItemProperties {
            Other,
            $($descriptor(families!(@store $mode $fields)),)+
        }

        impl ItemProperties {
            pub(super) fn new(kind:ItemKind)->Self {
                match kind {
                    $(ItemKind::$first $(| ItemKind::$alias)* => Self::$descriptor(Default::default()),)+
                    _=>Self::Other,
                }
            }
            #[inline]
            pub(super) fn slot(&self,id:Id)->Option<u32>{
                // Reject constants that cannot belong to any descriptor before
                // branching on the node kind. Locally declared fields without
                // a dispatch symbol must still be checked by the owner.
                if id.symbol().is_some() && !($($fields::has_constant(id))||+) {
                    return None;
                }
                self.descriptor_slot(id)
            }
            fn descriptor_slot(&self,id:Id)->Option<u32>{
                match self {
                    $(Self::$descriptor(_)=>$fields::slot(id),)+
                    Self::Other=>None,
                }
            }
            pub(super) fn accepts(&self,slot:u32,value:&PropertyValue)->bool{
                match self {
                    $(Self::$descriptor(_)=>$fields::accepts(slot,value),)+
                    Self::Other=>false,
                }
            }
            pub(super) fn key(&self,slot:u32)->Option<Id>{
                match self{
                    $(Self::$descriptor(_)=>$fields::key(slot),)+
                    Self::Other=>None,
                }
            }
            pub(super) fn get(&self,slot:u32)->Option<PropertyRef<'_>>{
                match self{
                    $(Self::$descriptor(fields)=>families!(@get $mode fields $fields).get(slot),)+
                    Self::Other=>None,
                }
            }
            #[inline]
            pub(super) fn mask(&self)->u64{
                match self{
                    $(Self::$descriptor(fields)=>families!(@get $mode fields $fields).mask(),)+
                    Self::Other=>0,
                }
            }
            pub(super) fn shared_with(&self,other:&Self)->bool {
                match (self,other) {
                    (Self::Other, Self::Other) => true,
                    $((Self::$descriptor(a),Self::$descriptor(b))=>families!(@same $mode a b),)+
                    _=>false,
                }
            }
            pub(super) fn replace(&mut self,id:Id,slot:u32,value:Option<PropertyValue>)->Result<Option<PropertyValue>,PropertyValue>{
                let previous=match self{
                    $(Self::$descriptor(fields)=>families!(@replace $mode fields slot value),)+
                    Self::Other=>return Ok(None),
                }?;
                if let Self::ComboBox(Some(fields))=self && matches!(id,Id::CURRENT_INDEX|Id::CURRENT_VALUE) {
                    Rc::make_mut(fields).refresh_selection();
                }
                Ok(previous)
            }
        }

        $(
            impl NodeProperties {
                #[inline]
                pub fn $get(&self)->Option<&$fields>{
                    match &self.item {
                        ItemProperties::$descriptor(fields)=>Some(families!(@get $mode fields $fields)),
                        _=>None,
                    }
                }
            }
            impl Node {
                #[inline]
                pub fn $node_get(&self)->Option<&$fields> {self.properties.$get()}
            }
            families!(@schema $descriptor $fields $get $first $(; $($variant=>$kind),+)? $($scope)?);
            families!(@writer NodeBuilder, $writer $fields $first $(| $alias)*);
            families!(@writer NodeEdit<'_>, $writer $fields $first $(| $alias)*);
        )+
    };
    (@store Inline $fields:ident)=>{$fields};
    (@store Shared $fields:ident)=>{Option<Rc<$fields>>};
    (@get Inline $v:ident $fields:ident)=>{$v};
    (@get Shared $v:ident $fields:ident)=>{$v.as_deref().unwrap_or($fields::DEFAULT)};
    (@same Inline $a:ident $b:ident)=>{$a==$b};
    (@same Shared $a:ident $b:ident)=>{
        match ($a,$b) {
            (Some(a),Some(b))=>Rc::ptr_eq(a,b),
            (None,None)=>true,
            _=>false,
        }
    };
    (@replace Inline $fields:ident $slot:ident $value:ident)=>{$fields.replace($slot,$value)};
    (@replace Shared $fields:ident $slot:ident $value:ident)=>{blocks::swap($fields,$slot,$value)};
    (@schema $descriptor:ident $fields:ident $get:ident $first:ident Layout)=>{
        // A layout-local descriptor has no runtime behavior type. The
        // payload tag was selected from the concrete node kind at creation.
        impl<D:?Sized> ItemSchema<D> for $fields {
            fn try_props<'n>(_:&D,node:&'n Node)->Result<&'n Self,ItemMismatch>{
                node.properties.$get().ok_or(ItemMismatch{expected:ItemKind::$first,actual:node.kind})
            }
        }
    };
    (@schema $descriptor:ident $fields:ident $get:ident $first:ident $(; $($variant:ident=>$kind:ident),+)?)=>{
        impl ItemSchema<items::$descriptor> for $fields {
            #[inline]
            fn try_props<'n>(descriptor:&items::$descriptor,node:&'n Node)->Result<&'n Self,ItemMismatch>{
                let expected=families!(@kind descriptor $descriptor $first $(; $($variant=>$kind),+)?);
                let mismatch=ItemMismatch{expected,actual:node.kind};
                families!(@guard mismatch $(; $($variant=>$kind),+)?);
                node.properties.$get().ok_or(mismatch)
            }
        }
    };
    (@kind $this:ident $descriptor:ident $first:ident)=>{{let _=$this; ItemKind::$first}};
    (@kind $this:ident $descriptor:ident $first:ident; $($variant:ident=>$kind:ident),+)=>{
        match $this {$(items::$descriptor::$variant=>ItemKind::$kind,)+}
    };
    (@guard $mismatch:ident)=>{};
    (@guard $mismatch:ident; $($variant:ident=>$kind:ident),+)=>{
        if $mismatch.expected!=$mismatch.actual {return Err($mismatch);}
    };
    (@writer $owner:ty, $writer:ident $fields:ident $first:ident $(|$alias:ident)*)=>{
        impl $owner {
            pub fn $writer(&mut self)->Result<PropertyWriter<'_,$fields>,ItemMismatch>{
                let actual=self.input_kind();
                if !matches!(actual,ItemKind::$first $(|ItemKind::$alias)*) {
                    return Err(ItemMismatch{expected:ItemKind::$first,actual});
                }
                Ok(PropertyWriter::new(self))
            }
        }
    };
}

super::blocks::scene_registry!(families);
