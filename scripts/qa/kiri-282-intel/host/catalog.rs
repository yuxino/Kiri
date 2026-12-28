mod core {pub mod asset {#[derive(PartialEq)]pub enum CaptureKind{Video}}}
mod state {
    use super::*;
    pub struct Asset { pub id:Uuid,pub path:PathBuf,pub kind:crate::core::asset::CaptureKind,pub trashed_at:Option<f64> }
    pub struct Catalog{pub a:Asset}
    pub struct AppState{pub library:Mutex<Catalog>}
    impl Catalog{
        pub fn library(&mut self)->Result<&Self,()>{Ok(self)}
        pub fn expected_library_id(&self)->Uuid{Uuid::from_u128(42)}
        pub fn expected_library_generation(&self)->Uuid{Uuid::from_u128(43)}
        pub fn asset_by_id(&self,id:&Uuid)->Option<&Asset>{(self.a.id==*id).then_some(&self.a)}
        pub fn readable_asset_url(&self,asset:&Asset)->Result<PathBuf,()>{Ok(asset.path.clone())}
    }
}
